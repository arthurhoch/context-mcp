#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

use rcgen::{
    BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
use reqwest::{Certificate, Client, Response, StatusCode, header};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Child,
    time::timeout,
};

const BINARY: &str = env!("CARGO_BIN_EXE_context-mcp");

fn certificates(directory: &Path) -> Certificate {
    let mut root = CertificateParams::new(Vec::new()).unwrap();
    root.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    root.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    let root_key = KeyPair::generate().unwrap();
    let ca = root.self_signed(&root_key).unwrap();
    let issuer = Issuer::new(root, root_key);
    let mut server = CertificateParams::new(vec!["127.0.0.1".into()]).unwrap();
    server.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let server_key = KeyPair::generate().unwrap();
    let cert = server.signed_by(&server_key, &issuer).unwrap();
    fs::write(directory.join("server.pem"), cert.pem()).unwrap();
    fs::write(directory.join("server.key"), server_key.serialize_pem()).unwrap();
    Certificate::from_der(ca.der().as_ref()).unwrap()
}

async fn start(config: &Path, directory: &Path, wiki: bool) -> (Child, String) {
    let mut command = tokio::process::Command::new(BINARY);
    command
        .arg("--config")
        .arg(config)
        .args([
            "serve-https",
            "--listen",
            "127.0.0.1:0",
            "--host",
            "127.0.0.1",
            "--cert",
        ])
        .arg(directory.join("server.pem"))
        .arg("--key")
        .arg(directory.join("server.key"));
    if wiki {
        command.arg("--wiki");
    }
    let mut child = command
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(child.stderr.take().unwrap()).lines();
    let message = timeout(Duration::from_secs(10), stderr.next_line())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let address = message.strip_prefix("HTTPS listening on ").expect(&message);
    (child, format!("https://{address}/mcp"))
}

fn cli(config: &Path, args: &[&str]) -> Value {
    let output = Command::new(BINARY)
        .arg("--config")
        .arg(config)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).unwrap()
}

fn request(
    client: &Client,
    endpoint: &str,
    method: &str,
    params: Value,
) -> reqwest::RequestBuilder {
    client
        .post(endpoint)
        .header(header::ACCEPT, "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2025-11-25")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}))
}

async fn result(response: Response) -> Value {
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().get("Mcp-Session-Id").is_none());
    let payload: Value = response.json().await.unwrap();
    assert!(payload.get("error").is_none(), "{payload}");
    payload["result"].clone()
}

#[tokio::test]
async fn https_authenticates_each_request_and_revokes_one_device_live() {
    let root = tempfile::tempdir().unwrap();
    let demo = root.path().join("demo");
    let created = Command::new(BINARY)
        .arg("demo")
        .arg(&demo)
        .output()
        .unwrap();
    assert!(created.status.success(), "{:?}", created.stderr);
    let config = demo.join("catalog.toml");
    let ca = certificates(root.path());
    let (mut server, endpoint) = start(&config, root.path(), false).await;
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .add_root_certificate(ca)
        .build()
        .unwrap();

    let untrusted = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    assert!(
        request(&untrusted, &endpoint, "tools/list", json!({}))
            .send()
            .await
            .unwrap_err()
            .is_connect()
    );
    let unauth = request(&client, &endpoint, "tools/list", json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        unauth.headers()[header::WWW_AUTHENTICATE],
        "Bearer realm=\"context-mcp\""
    );
    let invalid = request(&client, &endpoint, "tools/list", json!({}))
        .bearer_auth(format!("ctxmcp_{}", "0".repeat(64)))
        .send()
        .await
        .unwrap();
    assert_eq!(invalid.status(), StatusCode::UNAUTHORIZED);

    let notebook = cli(&config, &["token", "create", "notebook"]);
    let desktop = cli(&config, &["token", "create", "desktop"]);
    let notebook_token = notebook["token"].as_str().unwrap();
    let desktop_token = desktop["token"].as_str().unwrap();
    assert!(notebook_token.len() == 71 && notebook_token != desktop_token);

    let duplicate = Command::new(BINARY)
        .arg("--config")
        .arg(&config)
        .args(["token", "create", "notebook"])
        .output()
        .unwrap();
    assert!(!duplicate.status.success());
    assert!(duplicate.stdout.is_empty());
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("TOKEN_ALREADY_EXISTS"));
    let listed = cli(&config, &["token", "list"]);
    assert_eq!(listed.as_array().unwrap().len(), 2);
    assert!(
        listed
            .as_array()
            .unwrap()
            .iter()
            .all(|token| token.get("token").is_none())
    );

    let initialized = result(
        request(
            &client,
            &endpoint,
            "initialize",
            json!({
                "protocolVersion":"2025-11-25",
                "capabilities":{},
                "clientInfo":{"name":"https-integration","version":"1"}
            }),
        )
        .bearer_auth(notebook_token)
        .send()
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(initialized["serverInfo"]["name"], "context-mcp");
    let listed = result(
        request(&client, &endpoint, "tools/list", json!({}))
            .bearer_auth(notebook_token)
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(listed["tools"].as_array().unwrap().len(), 4);

    for (name, value) in [
        (header::ORIGIN, "https://outside.invalid"),
        (header::HOST, "outside.invalid"),
    ] {
        let blocked = request(&client, &endpoint, "tools/list", json!({}))
            .bearer_auth(notebook_token)
            .header(name, value)
            .send()
            .await
            .unwrap();
        assert_eq!(blocked.status(), StatusCode::FORBIDDEN);
    }
    let oversized = client
        .post(&endpoint)
        .header(header::ACCEPT, "application/json, text/event-stream")
        .header(header::CONTENT_TYPE, "application/json")
        .bearer_auth(notebook_token)
        .body(vec![b' '; 160 * 1024 + 1])
        .send()
        .await
        .unwrap();
    assert_eq!(oversized.status(), StatusCode::PAYLOAD_TOO_LARGE);

    let filtered = result(
        request(
            &client,
            &endpoint,
            "tools/call",
            json!({
                "name":"record_context","arguments":{
                    "project_id":"sample-app","idempotency_key":"secret-filter",
                    "kind":"observation","summary":format!("sample {}", notebook_token)
                }
            }),
        )
        .bearer_auth(notebook_token)
        .send()
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(
        filtered["structuredContent"]["error"]["code"],
        "CONTENT_FILTERED"
    );
    assert!(!filtered.to_string().contains(notebook_token));

    let saved = result(
        request(
            &client,
            &endpoint,
            "tools/call",
            json!({
                "name":"record_context","arguments":{
                    "project_id":"sample-app","idempotency_key":"max-size-note",
                    "summary":"Large sample note", "body": "\"".repeat(64 * 1024)
                }
            }),
        )
        .bearer_auth(notebook_token)
        .send()
        .await
        .unwrap(),
    )
    .await;
    assert!(saved["structuredContent"]["page_reference_id"].is_string());

    let token_id = notebook["token_id"].as_str().unwrap();
    let revoked = cli(&config, &["token", "revoke", token_id]);
    assert!(revoked["revoked_at"].is_string());
    assert_eq!(revoked, cli(&config, &["token", "revoke", token_id]));
    let rejected = request(&client, &endpoint, "tools/list", json!({}))
        .bearer_auth(notebook_token)
        .send()
        .await
        .unwrap();
    assert_eq!(rejected.status(), StatusCode::UNAUTHORIZED);
    let search = result(
        request(
            &client,
            &endpoint,
            "tools/call",
            json!({
                "name":"search_context","arguments":{"project_id":"sample-app","query":"CONFIG-001"}
            }),
        )
        .bearer_auth(desktop_token)
        .send()
        .await
        .unwrap(),
    )
    .await;
    assert!(
        !search["structuredContent"]["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    server.kill().await.unwrap();
    let (mut restarted, endpoint) = start(&config, root.path(), false).await;
    assert_eq!(
        request(&client, &endpoint, "tools/list", json!({}))
            .bearer_auth(notebook_token)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(&client, &endpoint, "tools/list", json!({}))
            .bearer_auth(desktop_token)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    restarted.kill().await.unwrap();
}

#[tokio::test]
async fn html_wiki_reads_the_same_pages_as_mcp_with_revocable_authentication() {
    let root = tempfile::tempdir().unwrap();
    let demo = root.path().join("demo");
    let config = demo.join("catalog.toml");
    assert!(
        Command::new(BINARY)
            .arg("demo")
            .arg(&demo)
            .status()
            .unwrap()
            .success()
    );
    let token = cli(&config, &["token", "create", "wiki-device"]);
    let secret = token["token"].as_str().unwrap();
    let ca = certificates(root.path());
    let (mut server, endpoint) = start(&config, root.path(), true).await;
    let base = endpoint.strip_suffix("/mcp").unwrap();
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .add_root_certificate(ca)
        .build()
        .unwrap();

    let challenge = client.get(format!("{base}/wiki/")).send().await.unwrap();
    assert_eq!(challenge.status(), StatusCode::UNAUTHORIZED);
    assert!(
        challenge.headers()[header::WWW_AUTHENTICATE]
            .to_str()
            .unwrap()
            .starts_with("Basic")
    );
    let projects = client
        .get(format!("{base}/wiki"))
        .basic_auth("wiki", Some(secret))
        .send()
        .await
        .unwrap();
    assert_eq!(projects.status(), StatusCode::OK);
    assert!(
        projects
            .text()
            .await
            .unwrap()
            .contains("href=\"/wiki/sample-app\"")
    );
    let invalid_agent_auth = request(&client, &endpoint, "tools/list", json!({}))
        .basic_auth("wiki", Some(secret))
        .send()
        .await
        .unwrap();
    assert_eq!(invalid_agent_auth.status(), StatusCode::UNAUTHORIZED);

    let original = result(
        request(
            &client,
            &endpoint,
            "tools/call",
            json!({
                "name":"record_context","arguments":{
                    "project_id":"sample-app","idempotency_key":"site-note-v1",
                    "summary":"Draft guide","body":"Previous instructions."
                }
            }),
        )
        .bearer_auth(secret)
        .send()
        .await
        .unwrap(),
    )
    .await;
    let updated = result(
        request(
            &client,
            &endpoint,
            "tools/call",
            json!({
                "name":"record_context","arguments":{
                    "project_id":"sample-app","idempotency_key":"site-note-v2",
                    "investigation_id":original["structuredContent"]["investigation_id"],
                    "supersedes":original["structuredContent"]["entry_id"],
                    "summary":"Build & release","body":"UniqueMarker\n<script>alert(1)</script>"
                }
            }),
        )
        .bearer_auth(secret)
        .send()
        .await
        .unwrap(),
    )
    .await;
    let saved = &updated["structuredContent"];
    let id = saved["investigation_id"].as_str().unwrap();
    let related = result(
        request(
            &client,
            &endpoint,
            "tools/call",
            json!({"name":"record_context","arguments":{
                "project_id":"tools","idempotency_key":"site-related",
                "summary":"Retention policy","body":"UniqueMarker"
            }}),
        )
        .bearer_auth(secret)
        .send()
        .await
        .unwrap(),
    )
    .await;
    let related_id = related["structuredContent"]["investigation_id"]
        .as_str()
        .unwrap();
    let page_url = format!("{base}/wiki/sample-app/{id}");
    let project = client
        .get(format!("{base}/wiki/sample-app"))
        .query(&[("q", "UniqueMarker"), ("scope", "project")])
        .basic_auth("wiki", Some(secret))
        .send()
        .await
        .unwrap();
    assert_eq!(project.status(), StatusCode::OK);
    let navigation = project.text().await.unwrap();
    assert!(navigation.contains(&format!("/wiki/sample-app/{id}")));
    assert!(navigation.contains("Build &amp; release"));
    assert!(navigation.contains("&lt;script&gt;"));
    assert!(!navigation.contains("<script>"));
    assert!(!navigation.contains("Draft guide"));
    assert!(!navigation.contains("Retention policy"));
    let combined = client
        .get(format!("{base}/wiki/sample-app"))
        .query(&[("q", "UniqueMarker")])
        .basic_auth("wiki", Some(secret))
        .send()
        .await
        .unwrap();
    assert!(
        combined
            .text()
            .await
            .unwrap()
            .contains(&format!("/wiki/tools/{related_id}"))
    );
    let translated = client
        .get(format!("{base}/wiki/sample-app"))
        .query(&[("q", "política de retenção")])
        .basic_auth("wiki", Some(secret))
        .send()
        .await
        .unwrap();
    assert_eq!(translated.status(), StatusCode::OK);
    let translated = translated.text().await.unwrap();
    assert!(translated.contains(&format!(
        "href=\"/wiki/tools/{related_id}\">Retention policy</a>"
    )));

    let portuguese = result(
        request(
            &client,
            &endpoint,
            "tools/call",
            json!({"name":"record_context","arguments":{
                "project_id":"tools","idempotency_key":"site-retention-pt",
                "summary":"Descarte de arquivos","body":"Políticas de retenção definem o prazo do arquivo."
            }}),
        )
        .bearer_auth(secret)
        .send()
        .await
        .unwrap(),
    )
    .await;
    let portuguese_id = portuguese["structuredContent"]["investigation_id"]
        .as_str()
        .unwrap();
    let reverse = client
        .get(format!("{base}/wiki/sample-app"))
        .query(&[("q", "retention policies")])
        .basic_auth("wiki", Some(secret))
        .send()
        .await
        .unwrap();
    assert_eq!(reverse.status(), StatusCode::OK);
    let reverse = reverse.text().await.unwrap();
    let translated_link = format!("href=\"/wiki/tools/{portuguese_id}\">Descarte de arquivos</a>");
    assert_eq!(reverse.matches(&translated_link).count(), 1);
    assert!(reverse.contains("Políticas de retenção"));

    let page = client
        .get(&page_url)
        .basic_auth("wiki", Some(secret))
        .send()
        .await
        .unwrap();
    assert_eq!(page.status(), StatusCode::OK);
    assert_eq!(page.headers()[header::CACHE_CONTROL], "no-store");
    assert!(
        page.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("default-src 'none'")
    );
    let markup = page.text().await.unwrap();
    assert!(markup.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!markup.contains("<script>"));
    assert!(markup.contains(&format!(
        "<code>page:{id}</code> in <code>sample-app</code>"
    )));
    let prior_id = original["structuredContent"]["entry_id"].as_str().unwrap();
    let old_url = format!("{base}/wiki/sample-app/revision/{prior_id}");
    assert!(markup.contains(&format!("/wiki/sample-app/revision/{prior_id}")));
    let old = client
        .get(&old_url)
        .query(&[("before", "1")])
        .basic_auth("wiki", Some(secret))
        .send()
        .await
        .unwrap();
    let old_markup = old.text().await.unwrap();
    assert!(old_markup.contains("Previous instructions."));
    assert!(old_markup.contains(&format!("<code>entry:{prior_id}</code>")));
    assert!(old_markup.contains(&format!(
        "href=\"/wiki/sample-app/revision/{prior_id}\">Latest revisions"
    )));
    let wrong = client
        .get(format!("{base}/wiki/tools/{id}"))
        .basic_auth("wiki", Some(secret))
        .send()
        .await
        .unwrap();
    assert_eq!(wrong.status(), StatusCode::NOT_FOUND);
    assert!(wrong.text().await.unwrap().contains("Browse projects"));
    let denied = client
        .post(&page_url)
        .basic_auth("wiki", Some(secret))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::METHOD_NOT_ALLOWED);

    cli(
        &config,
        &["token", "revoke", token["token_id"].as_str().unwrap()],
    );
    let revoked = client
        .get(&page_url)
        .basic_auth("wiki", Some(secret))
        .send()
        .await
        .unwrap();
    assert_eq!(revoked.status(), StatusCode::UNAUTHORIZED);
    server.kill().await.unwrap();
}

#[tokio::test]
async fn html_wiki_shows_managed_projects_and_current_documents_without_restarting() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("catalog.toml");
    fs::write(&config, "config_version = 1\nstorage_dir = \"data\"\n").unwrap();
    let token = cli(&config, &["token", "create", "studio-wiki"]);
    let secret = token["token"].as_str().unwrap();
    let ca = certificates(root.path());
    let (mut server, endpoint) = start(&config, root.path(), true).await;
    let base = endpoint.strip_suffix("/mcp").unwrap();
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .add_root_certificate(ca)
        .build()
        .unwrap();

    let read = async |path: &str| {
        let response = client
            .get(format!("{base}{path}"))
            .basic_auth("wiki", Some(secret))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        response.text().await.unwrap()
    };
    let record = async |arguments: Value| {
        let response = result(
            request(
                &client,
                &endpoint,
                "tools/call",
                json!({"name":"record_context","arguments":arguments}),
            )
            .bearer_auth(secret)
            .send()
            .await
            .unwrap(),
        )
        .await;
        assert_eq!(response["isError"], false, "{response}");
        response["structuredContent"].clone()
    };

    assert!(read("/wiki/").await.contains("No projects yet"));
    record(json!({
        "action":"create_project",
        "project_id":"studio",
        "description":"A <studio> & documentation"
    }))
    .await;
    let empty_project = read("/wiki/").await;
    assert!(empty_project.contains("href=\"/wiki/studio\""));
    assert!(empty_project.contains("A &lt;studio&gt; &amp; documentation"));
    assert!(empty_project.contains("No pages yet"));

    let draft = record(json!({
        "project_id":"studio",
        "idempotency_key":"studio-draft",
        "summary":"Draft schedule",
        "body":"Initial instructions."
    }))
    .await;
    record(json!({
        "project_id":"studio",
        "idempotency_key":"studio-current",
        "investigation_id":draft["investigation_id"],
        "supersedes":draft["entry_id"],
        "summary":"Schedule & rollout",
        "body":"Current instructions."
    }))
    .await;

    let page_id = draft["investigation_id"].as_str().unwrap();
    let page_path = format!("/wiki/studio/{page_id}");
    let link = format!("href=\"{page_path}\">Schedule &amp; rollout</a>");
    let overview = read("/wiki/").await;
    assert!(overview.contains("1 page · Latest page"));
    assert!(overview.contains(&link));
    assert!(!overview.contains("Draft schedule"));
    assert!(read("/wiki/studio").await.contains(&link));
    assert!(read(&page_path).await.contains("Current instructions."));

    let entry_id = draft["entry_id"].as_str().unwrap();
    let revision = read(&format!("/wiki/studio/revision/{entry_id}")).await;
    assert!(revision.contains("Initial instructions."));

    let mut linked_pages = Vec::new();
    for (id, title) in [
        ("general", "Fixture Handbook"),
        ("tools", "Tooling Handbook"),
    ] {
        record(json!({"action":"create_project","project_id":id,"description":"Documentation fixture"})).await;
        let page = record(json!({"project_id":id,"idempotency_key":"handbook","summary":title,"body":"Synthetic handbook"})).await;
        linked_pages.push(format!(
            "href=\"/wiki/{id}/{}\">{title}</a>",
            page["investigation_id"].as_str().unwrap()
        ));
    }
    record(
        json!({"action":"configure_project_search","project_id":"studio",
        "shared_context":"general","related_projects":["tools"]}),
    )
    .await;
    let automatic = read("/wiki/studio?q=Handbook").await;
    let restricted = read("/wiki/studio?q=Handbook&scope=project").await;
    for link in linked_pages {
        assert!(automatic.contains(&link));
        assert!(!restricted.contains(&link));
    }
    assert!(restricted.contains("value=\"project\" checked"));
    server.kill().await.unwrap();
}

#[tokio::test]
async fn html_wiki_browses_current_rules_and_project_tickets_saved_through_mcp() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("catalog.toml");
    fs::write(&config, "config_version = 1\nstorage_dir = \"data\"\n").unwrap();
    let token = cli(&config, &["token", "create", "rules-and-tickets-wiki"]);
    let secret = token["token"].as_str().unwrap();
    let ca = certificates(root.path());
    let (mut server, endpoint) = start(&config, root.path(), true).await;
    let base = endpoint.strip_suffix("/mcp").unwrap();
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .add_root_certificate(ca)
        .build()
        .unwrap();
    let read = async |path: &str| {
        let response = client
            .get(format!("{base}{path}"))
            .basic_auth("wiki", Some(secret))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        response.text().await.unwrap()
    };
    let record = async |arguments: Value| {
        let response = result(
            request(
                &client,
                &endpoint,
                "tools/call",
                json!({"name":"record_context","arguments":arguments}),
            )
            .bearer_auth(secret)
            .send()
            .await
            .unwrap(),
        )
        .await;
        assert_eq!(response["isError"], false, "{response}");
    };

    for project_id in ["studio", "office"] {
        record(json!({
            "action":"create_project","project_id":project_id,"description":"Wiki fixture"
        }))
        .await;
    }
    record(json!({
        "action":"save_rule","rule_id":"review",
        "scope":"global","text":"Review & <preview> all changes."
    }))
    .await;
    record(json!({
        "action":"save_rule","rule_id":"labels",
        "scope":"public","project_id":"studio","text":"Use accessible labels."
    }))
    .await;
    record(json!({
        "action":"save_rule","rule_id":"schedule",
        "scope":"project","project_id":"studio","text":"Studio scheduling rule."
    }))
    .await;

    let home = read("/wiki/").await;
    assert!(home.contains("href=\"/wiki/-/rules\""));
    let denied = client
        .get(format!("{base}/wiki/-/rules"))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
    for path in ["/wiki/-/rules", "/wiki/office/rules"] {
        let rules = read(path).await;
        assert!(rules.contains("Review &amp; &lt;preview&gt; all changes."));
        assert!(rules.contains("Use accessible labels."));
        assert!(!rules.contains("Studio scheduling rule."));
    }
    let studio = read("/wiki/studio").await;
    assert!(studio.contains("href=\"/wiki/studio/rules\""));
    assert!(studio.contains("href=\"/wiki/studio/tickets\""));
    let rules = read("/wiki/studio/rules").await;
    assert!(rules.contains("Studio scheduling rule."));
    assert!(rules.contains("Use accessible labels."));
    assert!(rules.contains("Review &amp; &lt;preview&gt; all changes."));
    record(json!({
        "action":"save_rule","rule_id":"labels","scope":"public","project_id":"studio",
        "text":"Use accessible names on controls.","expected_revision":1
    }))
    .await;
    let rules = read("/wiki/-/rules").await;
    assert!(rules.contains("Use accessible names on controls."));
    assert!(rules.contains("Revision 2"));
    assert!(!rules.contains("Use accessible labels."));

    record(json!({
        "action":"save_ticket","project_id":"studio","ticket_id":"..",
        "title":"Schedule & review","body":"Check <schedule> at the studio.","status":"open"
    }))
    .await;
    for number in 1..=12 {
        record(json!({
            "action":"save_ticket","project_id":"studio","ticket_id":format!("fixture-{number}"),
            "title":format!("Fixture ticket {number}"),"body":"","status":"open"
        }))
        .await;
    }

    let first = read("/wiki/studio/tickets?status=open").await;
    assert!(first.contains("Fixture ticket 12"));
    assert!(!first.contains("Schedule &amp; review"));
    let (before_link, _) = first.split_once("\">More tickets</a>").unwrap();
    let (_, url) = before_link.rsplit_once("href=\"").unwrap();
    let continuation = url.replace("&amp;", "&");
    let second = read(&continuation).await;
    let ticket_path = "/wiki/studio/ticket?ticket_id=..";
    assert!(second.contains(&format!("href=\"{ticket_path}\"")));
    assert!(second.contains("Schedule &amp; review"));
    assert!(second.contains("Previous tickets"));
    let ticket = read(ticket_path).await;
    assert!(ticket.contains("Check &lt;schedule&gt; at the studio."));
    assert!(ticket.contains("Open · Revision 1"));

    record(json!({
        "action":"save_ticket","project_id":"studio","ticket_id":"..",
        "title":"Schedule & review","body":"Schedule verified.","status":"done",
        "expected_revision":1
    }))
    .await;

    let restarted = read(&continuation).await;
    assert!(restarted.contains("Tickets changed. Showing the first page again."));
    assert!(!restarted.contains("Schedule &amp; review"));
    let done = read("/wiki/studio/tickets?status=done").await;
    assert!(done.contains("Schedule &amp; review"));
    assert!(!done.contains("Fixture ticket"));
    let current = read(ticket_path).await;
    assert!(current.contains("Done · Revision 2"));
    assert!(current.contains("Schedule verified."));
    let unrelated = client
        .get(format!("{base}/wiki/office/ticket?ticket_id=.."))
        .basic_auth("wiki", Some(secret))
        .send()
        .await
        .unwrap();
    assert_eq!(unrelated.status(), StatusCode::NOT_FOUND);
    server.kill().await.unwrap();
}

#[tokio::test]
async fn html_wiki_keeps_search_filters_when_a_write_invalidates_pagination() {
    let root = tempfile::tempdir().unwrap();
    let demo = root.path().join("demo");
    let config = demo.join("catalog.toml");
    assert!(
        Command::new(BINARY)
            .arg("demo")
            .arg(&demo)
            .status()
            .unwrap()
            .success()
    );
    let token = cli(&config, &["token", "create", "wiki-pagination"]);
    let secret = token["token"].as_str().unwrap();
    let ca = certificates(root.path());
    let (mut server, endpoint) = start(&config, root.path(), true).await;
    let base = endpoint.strip_suffix("/mcp").unwrap();
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .add_root_certificate(ca)
        .build()
        .unwrap();
    let project_url = format!("{base}/wiki/sample-app");

    let write_note = async |number| {
        let response = result(
            request(
                &client,
                &endpoint,
                "tools/call",
                json!({"name":"record_context","arguments":{
                    "project_id":"tools","idempotency_key":format!("wiki-note-{number}"),
                    "summary":format!("PaginationMarker step {number}"),
                    "body":"Synthetic page used to cross a pagination boundary."
                }}),
            )
            .bearer_auth(secret)
            .send()
            .await
            .unwrap(),
        )
        .await;
        assert_eq!(response["isError"], false, "{response}");
    };
    for number in 0..13 {
        write_note(number).await;
    }

    let response = client
        .get(&project_url)
        .query(&[("q", "PaginationMarker")])
        .basic_auth("wiki", Some(secret))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let first_page = response.text().await.unwrap();
    let (_, cursor) = first_page.split_once("name=\"cursor\" value=\"").unwrap();
    let (cursor, _) = cursor.split_once('"').unwrap();
    write_note(13).await;

    let response = client
        .get(&project_url)
        .query(&[
            ("q", "PaginationMarker"),
            ("scope", "all"),
            ("cursor", cursor),
        ])
        .basic_auth("wiki", Some(secret))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let markup = response.text().await.unwrap();
    assert!(markup.contains("Showing the first page again"));
    assert!(markup.contains("value=\"PaginationMarker\""));
    assert!(markup.contains("name=\"scope\" value=\"all\""));
    assert!(markup.contains("PaginationMarker step 13</a>"));
    server.kill().await.unwrap();
}
