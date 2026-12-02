#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::Duration,
};

use rusqlite::Connection;
use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout},
    time::timeout,
};

fn binary() -> std::ffi::OsString {
    std::env::var_os("CONTEXT_MCP_TEST_BINARY")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_context-mcp").into())
}

struct Client {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: u64,
}

impl Client {
    async fn start(config: &Path) -> Self {
        let mut process = tokio::process::Command::new(binary());
        let mut child = process
            .args(["--config"])
            .arg(config)
            .arg("serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut client = Self {
            input: child.stdin.take().unwrap(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
            id: 1,
        };
        let initialized = client
            .rpc(
                "initialize",
                json!({
                    "protocolVersion":"2025-11-25",
                    "capabilities":{},
                    "clientInfo":{"name":"context-test","version":"1"}
                }),
            )
            .await;
        assert_eq!(initialized["serverInfo"]["name"], "context-mcp");
        client
            .send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
            .await;
        client
    }

    async fn send(&mut self, value: Value) {
        let mut bytes = serde_json::to_vec(&value).unwrap();
        bytes.push(b'\n');
        self.input.write_all(&bytes).await.unwrap();
    }

    async fn request(&mut self, method: &str, params: Value) -> u64 {
        let id = self.id;
        self.id += 1;
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
            .await;
        id
    }

    async fn response(&mut self, id: u64) -> Value {
        timeout(Duration::from_secs(10), async {
            loop {
                let mut line = String::new();
                assert!(
                    self.output.read_line(&mut line).await.unwrap() > 0,
                    "server exited"
                );
                let value: Value =
                    serde_json::from_str(&line).expect("stdout must contain JSON-RPC only");
                if value["id"] == id {
                    assert!(value.get("error").is_none(), "protocol error: {value}");
                    return value["result"].clone();
                }
            }
        })
        .await
        .unwrap()
    }

    async fn rpc(&mut self, method: &str, params: Value) -> Value {
        let id = self.request(method, params).await;
        self.response(id).await
    }

    async fn call(&mut self, name: &str, arguments: Value) -> Value {
        self.rpc("tools/call", call(name, arguments)).await
    }

    async fn ok(&mut self, name: &str, arguments: Value) -> Value {
        content(self.call(name, arguments).await)
    }

    async fn error(&mut self, name: &str, arguments: Value, code: &str) {
        let result = self.call(name, arguments).await;
        assert_eq!(result["isError"], true, "{result}");
        assert_eq!(
            result["structuredContent"]["error"]["code"], code,
            "{result}"
        );
    }

    async fn close(self) {
        let Self {
            mut child, input, ..
        } = self;
        drop(input);
        let status = timeout(Duration::from_secs(5), child.wait())
            .await
            .unwrap()
            .unwrap();
        assert!(status.success());
    }
}

fn content(result: Value) -> Value {
    assert_eq!(result["isError"], false, "{result}");
    let value = result["structuredContent"].clone();
    let text = result["content"][0]["text"].as_str().unwrap();
    assert_eq!(serde_json::from_str::<Value>(text).unwrap(), value);
    assert!(text.len() <= 16_384);
    value
}

fn call(name: &str, arguments: Value) -> Value {
    json!({"name": name, "arguments": arguments})
}

struct Fixture {
    folder: TempDir,
    config: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let folder = tempdir().unwrap();
        let config = folder.path().join("catalog.toml");
        fs::write(
            &config,
            "config_version=1\nprojects_dir='catalog/projects'\nstorage_dir='data'\n",
        )
        .unwrap();
        fs::create_dir_all(folder.path().join("catalog/projects")).unwrap();
        let fixture = Self { folder, config };
        for project in ["primary", "other"] {
            fixture.add_project(project, "");
        }
        fixture
    }

    fn add_project(&self, project: &str, options: &str) {
        fs::create_dir_all(self.folder.path().join(project)).unwrap();
        fs::write(
            self.folder
                .path()
                .join(format!("catalog/projects/{project}.toml")),
            format!(
                "id='{project}'\ndescription='Synthetic project {project}'\n{options}\n\
                 [[sources]]\nid='code'\nroot='../../{project}'\nkind='code'\nversion='test-v1'\n\
                 include=['**/*.ps1','**/*.md','**/*.txt']\nexclude=['**/ignored/**']\n"
            ),
        )
        .unwrap();
    }

    fn source(&self, path: &str) -> PathBuf {
        self.folder.path().join("primary").join(path)
    }

    fn index(&self) -> Value {
        run(Command::new(binary())
            .arg("--config")
            .arg(&self.config)
            .args(["index", "primary"]))
    }
}

fn run(command: &mut Command) -> Value {
    serde_json::from_slice(&successful_output(command).stdout).unwrap()
}

fn successful_output(command: &mut Command) -> Output {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn read(project: &str, reference: &Value) -> Value {
    json!({"project_id":project,"reference_id":reference})
}

fn record(key: &str, summary: &str) -> Value {
    json!({"project_id":"primary","idempotency_key":key,"kind":"observation","summary":summary})
}

fn ticket(project_id: &str, ticket_id: &str, title: &str) -> Value {
    json!({
        "action":"save_ticket", "project_id":project_id, "ticket_id":ticket_id,
        "title":title, "body":"Verify the fixture before closing.", "status":"open"
    })
}

fn items(value: &Value) -> &[Value] {
    value["items"].as_array().unwrap()
}

fn project_ids(page: &Value) -> HashSet<&str> {
    items(page)
        .iter()
        .map(|item| item["project_id"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn demo_resolves_an_error_to_cause_and_verification_in_two_calls() {
    let root = tempdir().unwrap();
    let demo = root.path().join("demo");
    let created = run(Command::new(binary()).arg("demo").arg(&demo));
    let config = demo.join("catalog.toml");
    let refused = Command::new(binary())
        .arg("demo")
        .arg(&demo)
        .output()
        .unwrap();
    assert!(!refused.status.success());
    run(Command::new(binary())
        .arg("--config")
        .arg(&config)
        .arg("validate"));
    let index = run(Command::new(binary())
        .arg("--config")
        .arg(&config)
        .args(["index", "sample-app"]));
    assert_eq!(index["indexed_files"], 3);

    let mut client = Client::start(&config).await;
    let tools = client.rpc("tools/list", json!({})).await;
    let tools = tools["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 4);
    for name in [
        "list_projects",
        "search_context",
        "open_reference",
        "record_context",
    ] {
        let tool = tools.iter().find(|tool| tool["name"] == name).unwrap();
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert_eq!(tool["outputSchema"]["type"], "object");
        if name == "open_reference" {
            assert!(
                tool["inputSchema"]["required"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("project_id"))
            );
        }
        if matches!(name, "search_context" | "record_context") {
            assert_eq!(tool["inputSchema"]["anyOf"].as_array().unwrap().len(), 2);
        }
    }
    let projects = client.ok("list_projects", json!({})).await;
    assert_eq!(projects["items"][0]["project_id"], "geral");
    assert_eq!(projects["items"][0]["is_shared"], true);
    assert_eq!(projects["items"][1]["related_projects"], json!(["tools"]));
    let hits = client.ok("search_context", json!({
        "project_id":"sample-app","query":"Já tivemos o erro CONFIG-001 no validate-config.ps1?"
    })).await;
    assert_eq!(hits["meta"]["index_state"], "ready");
    assert_eq!(hits["items"][0]["kind"], "verified_fix");
    assert_eq!(hits["items"][1]["kind"], "diagnosis");
    assert_eq!(hits["items"][0]["version"], "fixture-v1");
    assert_eq!(
        hits["items"][0]["investigation_id"],
        created["investigation_id"]
    );
    let opened = client
        .ok(
            "open_reference",
            read("sample-app", &hits["items"][0]["reference_id"]),
        )
        .await;
    let evidence = items(&opened);
    assert_eq!(evidence[1]["purpose"], "cause");
    assert_eq!(evidence[1]["origin"]["path"], "validate-config.ps1");
    assert_eq!(evidence[1]["current_status"], "matches");
    assert!(
        evidence[1]["excerpt"]
            .as_str()
            .unwrap()
            .contains("throw 'CONFIG-001")
    );
    assert_eq!(evidence[2]["purpose"], "verification");
    assert_eq!(evidence[2]["origin"]["run_id"], "simulacao-002");
    assert!(
        evidence[2]["excerpt"]
            .as_str()
            .unwrap()
            .contains("caminho aceito")
    );
    assert!(
        evidence.iter().any(|item| item["kind"] == "attempt"
            && item["summary"].as_str().unwrap().contains("timeout"))
    );
    let first = client
        .ok(
            "open_reference",
            json!({
                "project_id":"sample-app","reference_id":hits["items"][0]["reference_id"],"limit":1
            }),
        )
        .await;
    assert_eq!(first["items"][0]["type"], "entry");
    let following = client
        .ok(
            "open_reference",
            json!({
                "project_id":"sample-app","reference_id":hits["items"][0]["reference_id"],
                "limit":2, "cursor":first["next_cursor"]
            }),
        )
        .await;
    assert_eq!(following["items"][0], evidence[1]);
    assert_eq!(following["items"][1], evidence[2]);
    println!(
        "demo search result {}\ndiagnosis {}\ncause {}\nverification {}",
        hits["items"][0]["reference_id"],
        hits["items"][1]["reference_id"],
        evidence[1],
        evidence[2]
    );
    client.close().await;
}

#[tokio::test]
async fn mcp_projects_share_the_catalog_across_running_clients() {
    let root = tempdir().unwrap();
    let config = root.path().join("catalog.toml");
    fs::write(&config, "config_version=1\nstorage_dir='data'\n").unwrap();

    let mut writer = Client::start(&config).await;
    let mut reader = Client::start(&config).await;
    assert!(items(&reader.ok("list_projects", json!({})).await).is_empty());

    let create = json!({
        "action":"create_project","project_id":"display-demo",
        "description":"Synthetic display runbooks"
    });
    let created = writer.ok("record_context", create.clone()).await;
    assert_eq!(
        created,
        json!({"project_id":"display-demo","description":"Synthetic display runbooks","created":true})
    );
    let replay = reader.ok("record_context", create).await;
    assert_eq!(replay["created"], false);
    reader
        .error(
            "record_context",
            json!({
                "action":"create_project","project_id":"display-demo",
                "description":"Different project"
            }),
            "PROJECT_EXISTS",
        )
        .await;

    let listed = reader.ok("list_projects", json!({})).await;
    assert_eq!(items(&listed).len(), 1);
    assert_eq!(listed["items"][0]["project_id"], "display-demo");
    assert_eq!(listed["items"][0]["sources"], json!([]));
    let saved = reader
        .ok(
            "record_context",
            json!({
                "project_id":"display-demo","idempotency_key":"display-checks",
                "summary":"Display deployment checklist","body":"Verify the playback loop."
            }),
        )
        .await;
    let found = writer
        .ok(
            "search_context",
            json!({"project_id":"display-demo","query":"checklist","kind":"note"}),
        )
        .await;
    assert_eq!(
        found["items"][0]["page_reference_id"],
        saved["page_reference_id"]
    );
    let opened = writer
        .ok(
            "open_reference",
            read("display-demo", &saved["page_reference_id"]),
        )
        .await;
    assert_eq!(opened["items"][1]["text"], "Verify the playback loop.");

    writer
        .ok(
            "record_context",
            json!({"action":"create_project","project_id":"tasks-demo","description":"Synthetic tasks"}),
        )
        .await;
    let page = reader.ok("list_projects", json!({"limit":1})).await;
    assert_eq!(page["items"][0]["project_id"], "display-demo");
    assert!(page["next_cursor"].is_string());
    writer
        .ok(
            "record_context",
            json!({"action":"create_project","project_id":"another-demo","description":"Synthetic notes"}),
        )
        .await;
    reader
        .error(
            "list_projects",
            json!({"limit":1,"cursor":page["next_cursor"]}),
            "INVALID_CURSOR",
        )
        .await;

    assert!(!root.path().join("projects").exists());
    writer.close().await;
    reader.close().await;
}

#[tokio::test]
async fn managed_tickets_share_revisions_and_paginate_within_a_project() {
    let root = tempdir().unwrap();
    let config = root.path().join("catalog.toml");
    fs::write(&config, "config_version=1\nstorage_dir='data'\n").unwrap();
    let mut writer = Client::start(&config).await;
    let mut reader = Client::start(&config).await;
    for project_id in ["pipeline", "worker"] {
        writer
            .ok(
                "record_context",
                json!({"action":"create_project","project_id":project_id,"description":"Synthetic fixtures"}),
            )
            .await;
    }

    let request = ticket("pipeline", "WORK-1.2", "Check the synthetic import");
    let created = writer.ok("record_context", request.clone()).await;
    assert_eq!(created["ticket_id"], "work-1.2");
    assert_eq!(created["revision"], 1);
    assert_eq!(created["status"], "open");
    assert_eq!(reader.ok("record_context", request.clone()).await, created);
    reader
        .ok(
            "record_context",
            ticket("worker", "work-1.2", "Different project"),
        )
        .await;

    let exact = json!({"action":"list_tickets","project_id":"pipeline","ticket_id":"WORK-1.2"});
    let found = reader.ok("search_context", exact.clone()).await;
    assert_eq!(items(&found), &[created]);
    let mut edit = request.clone();
    edit["status"] = json!("in_progress");
    edit["expected_revision"] = json!(1);
    let changed = reader.ok("record_context", edit.clone()).await;
    assert_eq!(changed["revision"], 2);
    assert_eq!(writer.ok("record_context", edit).await, changed);
    let mut stale = request;
    stale["status"] = json!("blocked");
    stale["expected_revision"] = json!(1);
    writer
        .error("record_context", stale, "TICKET_CHANGED")
        .await;
    assert_eq!(items(&writer.ok("search_context", exact).await), &[changed]);

    writer
        .ok(
            "record_context",
            ticket("pipeline", "WORK-2", "Check the next fixture"),
        )
        .await;
    let mut page_request = json!({"action":"list_tickets","project_id":"pipeline","limit":1});
    let first = reader.ok("search_context", page_request.clone()).await;
    assert_eq!(first["items"][0]["ticket_id"], "work-2");
    page_request["cursor"] = first["next_cursor"].clone();
    assert!(page_request["cursor"].is_string());
    let second = reader.ok("search_context", page_request.clone()).await;
    assert_eq!(second["items"][0]["ticket_id"], "work-1.2");
    assert!(second["next_cursor"].is_null());

    let open = reader
        .ok(
            "search_context",
            json!({"action":"list_tickets","project_id":"pipeline","status":"open"}),
        )
        .await;
    assert_eq!(items(&open).len(), 1);
    assert_eq!(open["items"][0]["ticket_id"], "work-2");
    writer
        .ok(
            "record_context",
            ticket("pipeline", "WORK-3", "Check cursor invalidation"),
        )
        .await;
    reader
        .error("search_context", page_request, "INVALID_CURSOR")
        .await;
    writer.close().await;
    reader.close().await;
}

#[tokio::test]
async fn wiki_pages_are_searchable_and_keep_their_revisions() {
    let root = tempdir().unwrap();
    fs::create_dir(root.path().join("projects")).unwrap();
    let config = root.path().join("catalog.toml");
    fs::write(&config, include_str!("../examples/notebook/catalog.toml")).unwrap();
    fs::write(
        root.path().join("projects/notes.toml"),
        include_str!("../examples/notebook/projects/notes.toml"),
    )
    .unwrap();
    fs::write(
        root.path().join("projects/another.toml"),
        "id = 'another'\ndescription = 'Another space'",
    )
    .unwrap();

    let mut client = Client::start(&config).await;
    let body = format!(
        "Checklist\n{}MarcadorOmega",
        "Revisão diária.\n".repeat(2500)
    );
    let request = json!({
        "project_id":"notes", "idempotency_key":"checklist-v1",
        "summary":"Checklist de trabalho", "body":body
    });
    let original = client.ok("record_context", request.clone()).await;
    let replayed = client.ok("record_context", request).await;
    assert_eq!(replayed["replayed"], true);
    assert_eq!(replayed["page_reference_id"], original["page_reference_id"]);

    let hits = client
        .ok(
            "search_context",
            json!({"project_id":"notes","kind":"note","query":"MarcadorOmega"}),
        )
        .await;
    assert_eq!(hits["meta"]["index_state"], "not_searched");
    assert_eq!(items(&hits).len(), 1);
    assert_eq!(
        hits["items"][0]["page_reference_id"],
        original["page_reference_id"]
    );
    client
        .error(
            "open_reference",
            read("another", &original["page_reference_id"]),
            "REFERENCE_NOT_FOUND",
        )
        .await;

    let mut recovered = String::new();
    let mut cursor = Value::Null;
    loop {
        let page = client
            .ok(
                "open_reference",
                json!({
                    "project_id":"notes","reference_id":original["page_reference_id"],
                    "cursor":cursor,"include_timeline":false
                }),
            )
            .await;
        assert!(serde_json::to_vec(&page).unwrap().len() <= 16 * 1024);
        for item in items(&page)
            .iter()
            .filter(|item| item["type"] == "note_text")
        {
            recovered.push_str(item["text"].as_str().unwrap());
        }
        cursor = page["next_cursor"].clone();
        if cursor.is_null() {
            break;
        }
    }
    assert_eq!(recovered, body);

    let limited_read = |reference: &Value| {
        json!({
            "project_id":"notes", "reference_id":reference,
            "include_timeline":false, "limit":1
        })
    };
    let first = client
        .ok(
            "open_reference",
            limited_read(&original["page_reference_id"]),
        )
        .await;
    let original_cursor = &first["next_cursor"];
    assert!(original_cursor.is_string());

    let revision = client
        .ok(
            "record_context",
            json!({
                "project_id":"notes","idempotency_key":"checklist-v2",
                "investigation_id":original["investigation_id"],"supersedes":original["entry_id"],
                "summary":"Checklist atualizado","body":"Confira os testes."
            }),
        )
        .await;
    assert_eq!(revision["page_reference_id"], original["page_reference_id"]);
    let current = client
        .ok(
            "open_reference",
            read("notes", &revision["page_reference_id"]),
        )
        .await;
    assert_eq!(current["items"][0]["entry_id"], revision["entry_id"]);
    assert_eq!(current["items"][1]["text"], "Confira os testes.");
    assert_eq!(
        current["items"][2]["reference_id"],
        original["reference_id"]
    );
    client
        .error(
            "open_reference",
            json!({
                "project_id":"notes", "reference_id":revision["page_reference_id"],
                "include_timeline":false, "cursor":original_cursor
            }),
            "INVALID_CURSOR",
        )
        .await;
    let succinct = client
        .ok(
            "open_reference",
            limited_read(&revision["page_reference_id"]),
        )
        .await;
    let body_page = client
        .ok(
            "open_reference",
            json!({
                "project_id":"notes", "reference_id":revision["page_reference_id"],
                "include_timeline":false, "limit":1, "cursor":succinct["next_cursor"]
            }),
        )
        .await;
    assert_eq!(body_page["items"], json!([current["items"][1]]));
    assert_eq!(body_page["truncated"], false);
    let previous = client
        .ok("open_reference", read("notes", &original["reference_id"]))
        .await;
    assert_eq!(previous["items"][0]["entry_id"], original["entry_id"]);

    let recent = client
        .ok(
            "search_context",
            json!({"project_id":"notes","kind":"note"}),
        )
        .await;
    assert_eq!(items(&recent).len(), 1);
    assert_eq!(recent["items"][0]["reference_id"], revision["reference_id"]);
    let old_term = client
        .ok(
            "search_context",
            json!({"project_id":"notes","kind":"note","query":"MarcadorOmega"}),
        )
        .await;
    assert!(items(&old_term).is_empty());
    client
        .error(
            "record_context",
            json!({
                "project_id":"notes", "idempotency_key":"stale-edit",
                "investigation_id":original["investigation_id"], "supersedes":original["entry_id"],
                "summary":"Edição sobre uma revisão antiga"
            }),
            "PAGE_CHANGED",
        )
        .await;

    let id = original["investigation_id"].as_str().unwrap();
    let output = successful_output(
        Command::new(binary())
            .arg("--config")
            .arg(&config)
            .args(["export", "notes", id]),
    );
    let exported = String::from_utf8(output.stdout).unwrap();
    assert!(exported.contains(&body));
    assert!(exported.contains("Confira os testes."));
    client.close().await;
}

#[tokio::test]
async fn markdown_exports_saved_timeline_versions_and_evidence() {
    let root = tempdir().unwrap();
    let demo = root.path().join("demo");
    let created = run(Command::new(binary()).arg("demo").arg(&demo));
    let config = demo.join("catalog.toml");
    let investigation = created["investigation_id"].as_str().unwrap();
    let mut export = Command::new(binary());
    export
        .arg("--config")
        .arg(&config)
        .args(["export", "sample-app", investigation]);
    let before = successful_output(&mut export).stdout;
    assert_eq!(
        before,
        fs::read(created["markdown"].as_str().unwrap()).unwrap()
    );
    let before = String::from_utf8(before).unwrap();
    let positions: Vec<_> = ["symptom", "attempt", "diagnosis", "verified_fix"]
        .into_iter()
        .enumerate()
        .map(|(i, kind)| before.find(&format!("### {} · {kind}\n", i + 1)).unwrap())
        .collect();
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(before.contains("Versão do registro: ` fixture-v1 `"));
    assert!(before.contains("Versão da evidência: ` fixture-v1 `"));
    assert!(before.contains("simulacao-002.log:2–4"));
    assert!(before.contains("RESULTADO: caminho aceito"));
    assert!(before.contains("158b307e4cd9849a1186fe4f0b03fcdf6f68004134737f86324d52434de30131"));

    fs::remove_file(demo.join("app-src/validate-config.ps1")).unwrap();
    assert_eq!(before.as_bytes(), successful_output(&mut export).stdout);

    let mut client = Client::start(&config).await;
    let excerpt = "```md\n<img src=https://example.invalid/image>\n```";
    let added = client.ok("record_context", json!({
        "project_id":"sample-app","investigation_id":investigation,"idempotency_key":"extra-run",
        "kind":"observation","summary":"Outro recorte de fixture","version":"fixture-v2",
        "evidence":[{"type":"pasted","purpose":"context","origin":"saída fictícia",
            "text":excerpt,"version":"recorte-v3","run_id":"extra-run"}]
    })).await;
    let stored = client
        .ok(
            "open_reference",
            read("sample-app", &added["evidence"][0]["reference_id"]),
        )
        .await;
    let after = String::from_utf8(successful_output(&mut export).stdout).unwrap();
    assert!(after.starts_with(&before));
    assert!(after.contains("fixture-v2"));
    assert!(after.contains("recorte-v3"));
    assert!(after.contains(stored["items"][0]["sha256"].as_str().unwrap()));
    assert!(after.contains(&format!("\n````\n{excerpt}\n````\n")));
    let wrong_project = Command::new(binary())
        .arg("--config")
        .arg(&config)
        .args(["export", "geral", investigation])
        .output()
        .unwrap();
    assert!(!wrong_project.status.success());
    assert!(wrong_project.stdout.is_empty());
    assert!(String::from_utf8_lossy(&wrong_project.stderr).contains("INVESTIGATION_NOT_FOUND"));
    client.close().await;
}

#[tokio::test]
async fn wiki_search_previews_match_text_without_including_file_hits() {
    let fixture = Fixture::new();
    fs::write(
        fixture.source("guide.md"),
        "O processo UsaMarcador precisa de revisão.",
    )
    .unwrap();
    fixture.index();
    let mut client = Client::start(&fixture.config).await;
    let body = format!(
        "{}O processo UsaMarcador inclui uma verificação após a publicação.",
        "Descrição anterior do procedimento. ".repeat(40),
    );
    let saved = client
        .ok(
            "record_context",
            json!({"project_id":"primary","idempotency_key":"wiki-preview", "summary":"Revisão da publicação", "body":body}),
        )
        .await;
    let matched = client
        .ok(
            "search_context",
            json!({"project_id":"primary","kind":"note","query":"UsaMarcador"}),
        )
        .await;
    assert_eq!(items(&matched).len(), 1);
    let hit = &items(&matched)[0];
    assert_eq!(hit["page_reference_id"], saved["page_reference_id"]);
    let preview = hit["preview"].as_str().unwrap();
    assert!(preview.contains("UsaMarcador"), "{preview}");
    assert!(preview.len() <= 360);
    let recent = client
        .ok(
            "search_context",
            json!({"project_id":"primary","kind":"note"}),
        )
        .await;
    assert!(items(&recent)[0].get("preview").is_none());
    client.close().await;
}

#[tokio::test]
async fn bilingual_queries_find_wiki_pages_within_the_requested_scope() {
    let fixture = Fixture::new();
    fixture.add_project("primary", "related_projects=['other']");
    let mut client = Client::start(&fixture.config).await;
    for (project, key, title, body) in [
        (
            "primary",
            "review-pt",
            "Revisão de código",
            "Revisões de código são registradas antes da aprovação.",
        ),
        (
            "primary",
            "review-en",
            "Code review",
            "Check the changes before approval. Reference RELEASE-927.",
        ),
        (
            "other",
            "review-both",
            "Code review workflow",
            "Fluxo de revisão de código. Release checklist.",
        ),
        (
            "primary",
            "connection-en",
            "Network recovery",
            "Recover from a connection error by checking that the endpoint is reachable.",
        ),
        (
            "primary",
            "retention-en",
            "Archive lifecycle",
            "Configure retention policies to expire archived records.",
        ),
    ] {
        client
            .ok(
                "record_context",
                json!({"project_id":project,"idempotency_key":key,"summary":title,"body":body}),
            )
            .await;
    }

    for query in ["revisão de código", "revisao de codigo"] {
        let all = client
            .ok(
                "search_context",
                json!({"project_id":"primary","kind":"note","query":query}),
            )
            .await;
        let titles: Vec<_> = items(&all)
            .iter()
            .map(|hit| hit["summary"].as_str().unwrap())
            .collect();
        assert_eq!(titles.len(), 3, "{titles:?}");
        assert!(titles.contains(&"Code review workflow"));
        let original = titles
            .iter()
            .position(|title| *title == "Revisão de código")
            .unwrap();
        let translated = titles
            .iter()
            .position(|title| *title == "Code review")
            .unwrap();
        assert!(original < translated, "{titles:?}");
    }

    let only_primary = client
        .ok(
            "search_context",
            json!({"project_id":"primary","kind":"note","query":"revisao de codigo","scope":"project"}),
        )
        .await;
    assert_eq!(items(&only_primary).len(), 2);
    assert_eq!(project_ids(&only_primary), HashSet::from(["primary"]));

    let plural = client
        .ok(
            "search_context",
            json!({"project_id":"primary","kind":"note","query":"políticas de retenção"}),
        )
        .await;
    let hit = &items(&plural)[0];
    assert_eq!(hit["summary"], "Archive lifecycle");
    assert!(
        hit["preview"]
            .as_str()
            .unwrap()
            .contains("retention policies")
    );

    for (query, expected) in [
        ("erro de conexão", "Network recovery"),
        ("RELEASE-927", "Code review"),
    ] {
        let page = client
            .ok(
                "search_context",
                json!({"project_id":"primary","kind":"note","query":query}),
            )
            .await;
        assert_eq!(
            items(&page).first().and_then(|hit| hit["summary"].as_str()),
            Some(expected),
            "{query}"
        );
    }

    let english = client
        .ok(
            "search_context",
            json!({"project_id":"primary","kind":"note","query":"code review"}),
        )
        .await;
    let titles: Vec<_> = items(&english)
        .iter()
        .map(|hit| hit["summary"].as_str().unwrap())
        .collect();
    assert_eq!(titles.len(), 3, "{titles:?}");
    assert!(titles.contains(&"Code review workflow"));
    let original = titles
        .iter()
        .position(|title| *title == "Code review")
        .unwrap();
    let translated = titles
        .iter()
        .position(|title| *title == "Revisão de código")
        .unwrap();
    assert!(original < translated, "{titles:?}");
    let english_only_primary = client
        .ok(
            "search_context",
            json!({"project_id":"primary","kind":"note","query":"code review","scope":"project"}),
        )
        .await;
    assert_eq!(items(&english_only_primary).len(), 2);
    assert_eq!(
        project_ids(&english_only_primary),
        HashSet::from(["primary"])
    );

    client
        .ok(
            "record_context",
            json!({
                "project_id":"primary", "idempotency_key":"retention-pt", "summary":"Descarte de arquivos",
                "body":"Políticas de retenção definem os prazos do arquivo. A retenção de dados termina após o prazo."
            }),
        )
        .await;
    for (query, title, expected_preview) in [
        ("code reviews", "Revisão de código", "Revisões de código"),
        (
            "retention policies",
            "Descarte de arquivos",
            "Políticas de retenção",
        ),
        (
            "data retention",
            "Descarte de arquivos",
            "retenção de dados",
        ),
        (
            "retention policies arquivo",
            "Descarte de arquivos",
            "Políticas de retenção",
        ),
    ] {
        let page = client
            .ok(
                "search_context",
                json!({"project_id":"primary","kind":"note","query":query}),
            )
            .await;
        let matches: Vec<_> = items(&page)
            .iter()
            .filter(|hit| hit["summary"] == title)
            .collect();
        assert_eq!(matches.len(), 1, "{query}: {page}");
        let hit = matches[0];
        assert!(
            hit["preview"].as_str().unwrap().contains(expected_preview),
            "{hit}"
        );
    }
    client.close().await;
}

#[tokio::test]
async fn search_uses_shared_and_direct_projects_with_references_to_the_right_owner() {
    let fixture = Fixture::new();
    fs::write(&fixture.config, "config_version=1\nprojects_dir='catalog/projects'\nstorage_dir='data'\nshared_context='geral'\n").unwrap();
    fixture.add_project("primary", "related_projects=['other','geral']");
    fixture.add_project("other", "related_projects=['unlinked']");
    fixture.add_project("unlinked", "");
    fixture.add_project("geral", "");
    let guide = fixture.folder.path().join("geral/padroes.md");
    fs::write(&guide, "TraceAnchor é o padrão geral de correlação.").unwrap();
    run(Command::new(binary())
        .arg("--config")
        .arg(&fixture.config)
        .args(["index", "geral"]));

    let mut client = Client::start(&fixture.config).await;
    for project in ["primary", "other", "unlinked"] {
        let mut request = record("trace", "TraceAnchor foi observado na execução");
        request["project_id"] = json!(project);
        client.ok("record_context", request).await;
    }
    let mut query = json!({"project_id":"primary","query":"TraceAnchor"});
    let all = client.ok("search_context", query.clone()).await;
    let hits = items(&all);
    assert_eq!(hits.len(), 3);
    assert_eq!(all["meta"]["index_state"], "not_indexed");
    assert_eq!(all["meta"]["searched_projects"][1]["project_id"], "geral");
    assert_eq!(all["meta"]["searched_projects"][1]["index_state"], "ready");
    for project in ["primary", "other", "geral"] {
        let hit = hits
            .iter()
            .find(|hit| hit["project_id"] == project)
            .unwrap();
        let opened = client
            .ok("open_reference", read(project, &hit["reference_id"]))
            .await;
        assert_eq!(opened["meta"]["project_id"], project);
        if project != "primary" {
            client
                .error(
                    "open_reference",
                    read("primary", &hit["reference_id"]),
                    "REFERENCE_NOT_FOUND",
                )
                .await;
        }
    }

    let page = client
        .ok(
            "search_context",
            json!({
                "project_id":"primary","query":"TraceAnchor","limit":1
            }),
        )
        .await;
    assert_eq!(items(&page), &hits[..1]);
    let tail = client
        .ok(
            "search_context",
            json!({
                "project_id":"primary","query":"TraceAnchor","cursor":page["next_cursor"]
            }),
        )
        .await;
    assert_eq!(items(&tail), &hits[1..]);
    for (scope, expected) in [
        ("project", HashSet::from(["primary"])),
        ("shared", HashSet::from(["geral"])),
        ("related", HashSet::from(["geral", "other"])),
    ] {
        query["scope"] = json!(scope);
        let response = client.ok("search_context", query.clone()).await;
        assert_eq!(project_ids(&response), expected);
    }

    let via_unlinked = client
        .ok(
            "search_context",
            json!({
                "project_id":"unlinked","query":"TraceAnchor","version":"test-v1"
            }),
        )
        .await;
    assert_eq!(items(&via_unlinked).len(), 1);
    assert_eq!(via_unlinked["items"][0]["project_id"], "geral");
    fs::write(guide, "TraceAnchor ganhou um novo texto no guia geral.").unwrap();
    query["scope"] = json!("all");
    let stale = client.ok("search_context", query).await;
    assert_eq!(
        stale["meta"]["searched_projects"][1]["index_state"],
        "stale"
    );
    assert_eq!(items(&stale).len(), 2);
    client.close().await;

    fs::write(
        fixture.folder.path().join("catalog/projects/geral.toml"),
        "id='geral'\ndescription='Decisões comuns sem fontes de arquivo'\n",
    )
    .unwrap();
    let mut client = Client::start(&fixture.config).await;
    let shared_decision = client
        .ok(
            "record_context",
            json!({
                "project_id":"geral","idempotency_key":"convention","kind":"decision",
                "summary":"LogConventionFixture descreve o padrão de correlação."
            }),
        )
        .await;
    let found = client
        .ok(
            "search_context",
            json!({
                "project_id":"unlinked","query":"LogConventionFixture"
            }),
        )
        .await;
    assert_eq!(
        found["items"][0]["reference_id"],
        shared_decision["reference_id"]
    );
    assert_eq!(found["items"][0]["project_id"], "geral");
    client
        .ok(
            "record_context",
            json!({
                "action":"configure_project_search","project_id":"primary",
                "related_projects":[],"clear_shared_context":true
            }),
        )
        .await;
    let overridden = client
        .ok(
            "search_context",
            json!({"project_id":"primary","query":"TraceAnchor"}),
        )
        .await;
    assert_eq!(project_ids(&overridden), HashSet::from(["primary"]));
    client
        .error(
            "search_context",
            json!({"project_id":"unlinked","scope":"shared"}),
            "SHARED_CONTEXT_NOT_CONFIGURED",
        )
        .await;
    client.close().await;
}

#[tokio::test]
async fn managed_search_scope_updates_both_running_clients_without_project_toml() {
    let root = tempdir().unwrap();
    let config = root.path().join("catalog.toml");
    fs::write(&config, "config_version=1\nstorage_dir='data'\n").unwrap();
    let mut writer = Client::start(&config).await;
    let mut reader = Client::start(&config).await;
    for id in ["catalog", "frontend", "integration", "fixtures"] {
        writer
            .ok(
                "record_context",
                json!({"action":"create_project","project_id":id,"description":"Search fixture"}),
            )
            .await;
        writer
            .ok(
                "record_context",
                json!({
                    "project_id":id,"idempotency_key":"link-search",
                    "summary":"CrossCatalogFixture note","body":format!("Fixture source: {id}")
                }),
            )
            .await;
    }

    let query = json!({"project_id":"frontend","query":"CrossCatalogFixture","kind":"note"});
    let initial = reader.ok("search_context", query.clone()).await;
    assert_eq!(project_ids(&initial), HashSet::from(["frontend"]));
    writer
        .ok(
            "record_context",
            json!({
                "action":"configure_project_search","project_id":"integration",
                "related_projects":["fixtures"]
            }),
        )
        .await;
    let configured = writer
        .ok(
            "record_context",
            json!({
                "action":"configure_project_search","project_id":"frontend",
                "related_projects":["catalog","integration"],"shared_context":"catalog"
            }),
        )
        .await;
    assert_eq!(configured["project_id"], "frontend");
    assert_eq!(configured["shared_context"], "catalog");
    assert_eq!(
        configured["related_projects"],
        json!(["catalog", "integration"])
    );

    let from_frontend = reader.ok("search_context", query.clone()).await;
    assert_eq!(
        project_ids(&from_frontend),
        HashSet::from(["frontend", "catalog", "integration"])
    );
    assert_eq!(items(&from_frontend).len(), 3);
    let recent = reader
        .ok(
            "search_context",
            json!({"project_id":"frontend","kind":"note"}),
        )
        .await;
    assert_eq!(project_ids(&recent), project_ids(&from_frontend));
    let shared_page = items(&from_frontend)
        .iter()
        .find(|hit| hit["project_id"] == "catalog")
        .unwrap();
    let opened = reader
        .ok(
            "open_reference",
            read("catalog", &shared_page["page_reference_id"]),
        )
        .await;
    assert_eq!(opened["items"][1]["text"], "Fixture source: catalog");
    let mut reverse = query.clone();
    reverse["project_id"] = json!("integration");
    let from_integration = reader.ok("search_context", reverse).await;
    assert_eq!(
        project_ids(&from_integration),
        HashSet::from(["integration", "catalog", "fixtures"])
    );
    let mut shared_query = query.clone();
    shared_query["scope"] = json!("shared");
    assert_eq!(
        project_ids(&reader.ok("search_context", shared_query.clone()).await),
        HashSet::from(["catalog"])
    );
    let mut related_query = query.clone();
    related_query["scope"] = json!("related");
    assert_eq!(
        project_ids(&reader.ok("search_context", related_query).await),
        HashSet::from(["catalog", "integration"])
    );

    let catalog = reader.ok("list_projects", json!({})).await;
    let shared = items(&catalog)
        .iter()
        .find(|item| item["project_id"] == "catalog")
        .unwrap();
    let frontend = items(&catalog)
        .iter()
        .find(|item| item["project_id"] == "frontend")
        .unwrap();
    assert_eq!(shared["is_shared"], true);
    assert_eq!(frontend["related_projects"], configured["related_projects"]);

    for (mut invalid, code) in [
        (
            json!({"related_projects":["missing"],"clear_shared_context":true}),
            "PROJECT_NOT_FOUND",
        ),
        (
            json!({"related_projects":[],"shared_context":"missing"}),
            "PROJECT_NOT_FOUND",
        ),
        (json!({"related_projects":["frontend"]}), "INVALID_ARGUMENT"),
        (json!({}), "INVALID_ARGUMENT"),
    ] {
        invalid["action"] = json!("configure_project_search");
        invalid["project_id"] = json!("frontend");
        writer.error("record_context", invalid, code).await;
    }
    assert_eq!(
        reader.ok("search_context", query.clone()).await,
        from_frontend
    );

    let mut paginated = query.clone();
    paginated["limit"] = json!(1);
    let page = reader.ok("search_context", paginated.clone()).await;
    assert!(page["next_cursor"].is_string());
    let cleared_links = writer
        .ok(
            "record_context",
            json!({"action":"configure_project_search","project_id":"frontend","related_projects":[]}),
        )
        .await;
    assert_eq!(cleared_links["shared_context"], "catalog");
    assert_eq!(cleared_links["related_projects"], json!([]));
    paginated["cursor"] = page["next_cursor"].clone();
    reader
        .error("search_context", paginated, "INVALID_CURSOR")
        .await;
    assert_eq!(
        project_ids(&reader.ok("search_context", query.clone()).await),
        HashSet::from(["frontend", "catalog"])
    );

    let cleared_shared = writer
        .ok(
            "record_context",
            json!({"action":"configure_project_search","project_id":"frontend","clear_shared_context":true}),
        )
        .await;
    assert!(cleared_shared["shared_context"].is_null());
    reader
        .error(
            "search_context",
            shared_query,
            "SHARED_CONTEXT_NOT_CONFIGURED",
        )
        .await;
    assert_eq!(
        project_ids(&reader.ok("search_context", query).await),
        HashSet::from(["frontend"])
    );

    writer.close().await;
    reader.close().await;
}

#[tokio::test]
async fn incremental_index_tracks_state_and_preserves_historical_evidence() {
    let fixture = Fixture::new();
    let mut client = Client::start(&fixture.config).await;
    let query = json!({"project_id":"primary","query":"validate-config.ps1"});
    client
        .error(
            "search_context",
            json!({"project_id":"primary","query":"validate-config.ps1","scope":"shared"}),
            "SHARED_CONTEXT_NOT_CONFIGURED",
        )
        .await;
    let empty = client.ok("search_context", query.clone()).await;
    assert_eq!(empty["meta"]["index_state"], "not_indexed");
    fixture.index();
    let empty = client.ok("search_context", query.clone()).await;
    assert_eq!(empty["meta"]["index_state"], "empty");

    let path = fixture.source("scripts");
    fs::create_dir(&path).unwrap();
    let script = path.join("validate-config.ps1");
    let original = "# ORIGINAL-042\nthrow 'Caminho de configuração ausente'\n";
    let utf16: Vec<_> = [0xff, 0xfe]
        .into_iter()
        .chain(original.encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    fs::write(&script, utf16).unwrap();
    fs::write(
        fixture.source("UNCHANGED.md"),
        "Unrelated build convention.",
    )
    .unwrap();
    assert_eq!(
        client.ok("search_context", query.clone()).await["meta"]["index_state"],
        "stale"
    );
    let first = fixture.index();
    assert_eq!(first["indexed_files"], 2);
    assert_eq!(first["changed_files"], 2);
    assert_eq!(fixture.index()["changed_files"], 0);
    let by_path = client
        .ok(
            "search_context",
            json!({"project_id":"primary","query":"scripts\\validate-config.ps1","version":"test-v1"}),
        )
        .await;
    assert_eq!(by_path["items"][0]["path"], "scripts/validate-config.ps1");
    let index_ref = &by_path["items"][0]["reference_id"];
    let no_hits = client
        .ok(
            "search_context",
            json!({"project_id":"primary","query":"Zoortanex"}),
        )
        .await;
    assert_eq!(no_hits["meta"]["index_state"], "ready");
    assert!(items(&no_hits).is_empty());

    let request = json!({"project_id":"primary","idempotency_key":"remember-cause","kind":"diagnosis",
        "summary":"ORIGINAL-042 diagnosis", "evidence":[{
            "type":"file","purpose":"cause","source_id":"code","path":"scripts\\validate-config.ps1","start_line":2
        }]
    });
    let saved = client.ok("record_context", request.clone()).await;
    let reference = &saved["evidence"][0]["reference_id"];
    let evidence = client
        .ok("open_reference", read("primary", reference))
        .await;
    assert_eq!(evidence["items"][0]["current_status"], "matches");

    fs::write(&script, "# MODIFIED-888\nEmit a successful result\n").unwrap();
    for old_reference in [index_ref, reference] {
        let historic = client
            .ok("open_reference", read("primary", old_reference))
            .await;
        assert_eq!(historic["items"][0]["current_status"], "changed");
        assert!(
            historic["items"][0]["excerpt"]
                .as_str()
                .unwrap()
                .contains("Caminho de configuração ausente")
        );
    }
    assert_eq!(fixture.index()["changed_files"], 1);
    client
        .error(
            "open_reference",
            read("primary", index_ref),
            "REFERENCE_NOT_FOUND",
        )
        .await;
    fs::remove_file(&script).unwrap();
    assert_eq!(fixture.index()["removed_files"], 1);
    let historic = client
        .ok("open_reference", read("primary", reference))
        .await;
    assert_eq!(
        historic["items"][0]["excerpt"],
        "throw 'Caminho de configuração ausente'"
    );
    assert_eq!(historic["items"][0]["current_status"], "missing");
    assert_eq!(
        client.ok("record_context", request).await["entry_id"],
        saved["entry_id"]
    );

    let correction = client.ok("record_context", json!({"project_id":"primary","idempotency_key":"correction",
        "investigation_id":saved["investigation_id"],"supersedes":saved["entry_id"],"kind":"contradiction",
        "summary":"ORIGINAL-042 no longer reproduces in the new file."
    })).await;
    let reopened = client
        .ok("open_reference", read("primary", &saved["reference_id"]))
        .await;
    assert!(
        items(&reopened)
            .iter()
            .any(|entry| entry["reference_id"] == correction["reference_id"])
    );

    let offline = fixture.folder.path().join("offline");
    fs::rename(fixture.source(""), &offline).unwrap();
    let failed = Command::new(binary())
        .arg("--config")
        .arg(&fixture.config)
        .args(["index", "primary", "--rebuild"])
        .output()
        .unwrap();
    assert!(!failed.status.success());
    let mut after_restart = Client::start(&fixture.config).await;
    let offline_result = after_restart
        .ok(
            "search_context",
            json!({"project_id":"primary", "query":"ORIGINAL-042"}),
        )
        .await;
    assert_eq!(offline_result["meta"]["index_state"], "unavailable");
    assert!(
        items(&offline_result)
            .iter()
            .any(|item| item["reference_id"] == saved["reference_id"])
    );
    fs::rename(offline, fixture.source("")).unwrap();
    assert_eq!(fixture.index()["changed_files"], 0);
    let rebuilt = run(Command::new(binary())
        .arg("--config")
        .arg(&fixture.config)
        .args(["index", "primary", "--rebuild"]));
    assert_eq!(rebuilt["changed_files"], 1);
    let historic = after_restart
        .ok("open_reference", read("primary", reference))
        .await;
    assert_eq!(
        historic["items"][0]["excerpt"],
        "throw 'Caminho de configuração ausente'"
    );
}

#[tokio::test]
async fn filters_files_paste_and_cross_project_references() {
    let fixture = Fixture::new();
    fs::write(fixture.folder.path().join("outside.txt"), "OUTSIDEMARKER").unwrap();
    for folder in ["logs", "target", "ignored"] {
        fs::create_dir(fixture.source(folder)).unwrap();
        fs::write(
            fixture.source(&format!("{folder}/report.txt")),
            "FILTERMARKER",
        )
        .unwrap();
    }
    fs::write(fixture.source(".env"), "TOPSECRET=fixture").unwrap();
    fs::write(
        fixture.source("example.md"),
        "FILTERMARKER\napi_key = sample-disposable-value",
    )
    .unwrap();
    fs::write(fixture.source("blob.txt"), b"FILTERMARKER\0\0").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        fixture.folder.path().join("outside.txt"),
        fixture.source("link.txt"),
    )
    .unwrap();

    let index = fixture.index();
    assert_eq!(index["indexed_files"], 0);
    let mut client = Client::start(&fixture.config).await;
    assert!(
        items(
            &client
                .ok(
                    "search_context",
                    json!({"project_id":"primary","query":"FILTERMARKER"})
                )
                .await
        )
        .is_empty()
    );
    for path in [
        "../outside.txt",
        "..\\outside.txt",
        "/outside.txt",
        "C:\\outside.txt",
        "x.txt:stream",
        ".env",
        "logs/report.txt",
        "example.md",
        "blob.txt",
    ] {
        let mut request = record("blocked-reference", "Check an excluded path");
        request["evidence"] = json!([{"type":"file","source_id":"code","path":path,"start_line":1,"purpose":"context"}]);
        client.error("record_context", request, "PATH_DENIED").await;
    }
    #[cfg(unix)]
    {
        let mut request = record("blocked-link", "Check an excluded path");
        request["evidence"] = json!([{"type":"file","source_id":"code","path":"link.txt","start_line":1,"purpose":"context"}]);
        client.error("record_context", request, "PATH_DENIED").await;
    }

    let mut pasted = record("paste", "Observed the simulated test result");
    pasted["kind"] = json!("verified_fix");
    client
        .error("record_context", pasted.clone(), "INVALID_ARGUMENT")
        .await;
    pasted["verification"] = json!("CLI accepted a fixture identifier");
    pasted["evidence"] = json!([{"type":"pasted","purpose":"verification","origin":"test stdout","text":"password: fake-example"}]);
    client
        .error("record_context", pasted.clone(), "CONTENT_FILTERED")
        .await;
    pasted["evidence"][0]["text"] = json!("x".repeat(2_001));
    client
        .error("record_context", pasted.clone(), "INVALID_ARGUMENT")
        .await;
    pasted["evidence"][0]["text"] = json!("ACCEPTED: fixture id 123");
    let saved = client.ok("record_context", pasted.clone()).await;
    let ref_id = &saved["evidence"][0]["reference_id"];
    let read_back = client.ok("open_reference", read("primary", ref_id)).await;
    assert_eq!(read_back["items"][0]["origin"]["type"], "pasted");
    assert_eq!(read_back["items"][0]["current_status"], "not_applicable");
    client
        .error(
            "open_reference",
            read("other", ref_id),
            "REFERENCE_NOT_FOUND",
        )
        .await;
    client
        .error(
            "open_reference",
            read("other", &saved["reference_id"]),
            "REFERENCE_NOT_FOUND",
        )
        .await;
    assert!(
        items(
            &client
                .ok(
                    "search_context",
                    json!({"project_id":"other","query":"simulated test result"})
                )
                .await
        )
        .is_empty()
    );
    pasted["project_id"] = json!("other");
    assert_ne!(
        client.ok("record_context", pasted).await["entry_id"],
        saved["entry_id"]
    );
}

#[tokio::test]
async fn result_byte_and_item_limits_offer_continuation() {
    let fixture = Fixture::new();
    let mut client = Client::start(&fixture.config).await;
    for ordinal in 0..18 {
        let request = record(
            &format!("n-{ordinal}"),
            &format!("BRIMSTONE {ordinal} {}", "x".repeat(1_350)),
        );
        client.ok("record_context", request).await;
    }
    let mut request = json!({"project_id":"primary","query":"BRIMSTONE","limit":50});
    let first = client.ok("search_context", request.clone()).await;
    assert_eq!(first["truncated"], true);
    assert_eq!(first["limit_reason"], "MAX_BYTES");
    request["cursor"] = first["next_cursor"].clone();
    let second = client.ok("search_context", request.clone()).await;
    assert_eq!(second["truncated"], false);
    let refs: HashSet<_> = items(&first)
        .iter()
        .chain(items(&second))
        .map(|item| item["reference_id"].as_str().unwrap())
        .collect();
    assert_eq!(refs.len(), 18);
    let limited = client
        .ok(
            "search_context",
            json!({"project_id":"primary","query":"BRIMSTONE","limit":1}),
        )
        .await;
    assert_eq!(items(&limited).len(), 1);
    assert_eq!(limited["limit_reason"], "MAX_ITEMS");
    client
        .ok(
            "record_context",
            record("later", "BRIMSTONE from a later session"),
        )
        .await;
    client
        .error("search_context", request, "INVALID_CURSOR")
        .await;
}

#[tokio::test]
async fn competing_processes_preserve_both_writes_and_deduplicate_retries() {
    let fixture = Fixture::new();
    let (mut a, mut b) = tokio::join!(
        Client::start(&fixture.config),
        Client::start(&fixture.config)
    );
    assert_ne!(a.child.id(), b.child.id());
    let started = a
        .ok(
            "record_context",
            record("initial", "RaceFixture initial test"),
        )
        .await;
    let mut left = record("left", "RaceFixture observed by process A");
    left["investigation_id"] = started["investigation_id"].clone();
    let mut right = record("right", "RaceFixture observed by process B");
    right["investigation_id"] = started["investigation_id"].clone();

    let db = Connection::open(fixture.folder.path().join("data/context.sqlite3")).unwrap();
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    let (left_id, right_id) = tokio::join!(
        a.request("tools/call", call("record_context", left.clone())),
        b.request("tools/call", call("record_context", right)),
    );
    let (a_written, b_written) = {
        let writes = async { tokio::join!(a.response(left_id), b.response(right_id)) };
        tokio::pin!(writes);
        assert!(
            timeout(Duration::from_millis(125), &mut writes)
                .await
                .is_err(),
            "writes must contend with the held SQLite lock"
        );
        db.execute_batch("COMMIT").unwrap();
        writes.await
    };
    let a_written = content(a_written);
    let b_written = content(b_written);
    assert_ne!(a_written["sequence"], b_written["sequence"]);
    let from_a = a
        .ok("open_reference", read("primary", &started["reference_id"]))
        .await;
    assert_eq!(items(&from_a).len(), 3);
    assert!(
        items(&from_a)
            .iter()
            .any(|item| item["reference_id"] == b_written["reference_id"])
    );
    let from_b = b
        .ok(
            "search_context",
            json!({"project_id":"primary","query":"RaceFixture"}),
        )
        .await;
    assert!(
        items(&from_b)
            .iter()
            .any(|item| item["reference_id"] == a_written["reference_id"])
    );

    left["idempotency_key"] = json!("both-use-this-key");
    let (one, two) = tokio::join!(
        a.ok("record_context", left.clone()),
        b.ok("record_context", left.clone()),
    );
    assert_eq!(one["entry_id"], two["entry_id"]);
    assert_ne!(one["replayed"], two["replayed"]);
    left["summary"] = json!("Different content for that key");
    b.error("record_context", left, "IDEMPOTENCY_CONFLICT")
        .await;

    println!(
        "distinct processes {:?} and {:?} committed sequences {} and {}; shared key returned {} twice",
        a.child.id(),
        b.child.id(),
        a_written["sequence"],
        b_written["sequence"],
        one["entry_id"]
    );
    a.close().await;
    b.close().await;
}

#[tokio::test]
async fn legacy_backups_restore_and_upgrade_with_saved_pages() {
    for version in [1, 2, 3] {
        check_legacy_backup_and_upgrade(version).await;
    }
}

async fn check_legacy_backup_and_upgrade(version: i64) {
    let fixture = Fixture::new();
    let mut client = Client::start(&fixture.config).await;
    let project_id = if version == 1 {
        "primary"
    } else {
        client
            .ok(
                "record_context",
                json!({
                    "action":"create_project","project_id":"managed-before-upgrade",
                    "description":"Synthetic managed project from SQLite v2"
                }),
            )
            .await;
        "managed-before-upgrade"
    };
    let body = "Check the display connection before restarting.";
    let saved = client
        .ok(
            "record_context",
            json!({
                "project_id":project_id,"idempotency_key":"legacy-page",
                "summary":"Legacy display runbook","body":body
            }),
        )
        .await;
    let previous_ticket = if version == 3 {
        Some(
            client
                .ok(
                    "record_context",
                    ticket(project_id, "LEGACY-1", "Ticket from before the upgrade"),
                )
                .await,
        )
    } else {
        None
    };
    client.close().await;

    let original_db = fixture.folder.path().join("data/context.sqlite3");
    {
        let conn = Connection::open(&original_db).unwrap();
        conn.execute_batch(
            "DROP TABLE project_search_settings; DROP TABLE shared_search_settings;",
        )
        .unwrap();
        if version < 3 {
            conn.execute_batch("DROP TABLE managed_rules; DROP TABLE tickets;")
                .unwrap();
        }
        if version == 1 {
            conn.execute_batch("DROP TABLE managed_projects;").unwrap();
        }
        conn.pragma_update(None, "user_version", version).unwrap();
    }
    let schema_version = |path: &Path| {
        Connection::open(path)
            .unwrap()
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap()
    };
    let validation = run(Command::new(binary())
        .arg("--config")
        .arg(&fixture.config)
        .arg("validate"));
    assert!(
        validation["projects"]
            .as_array()
            .unwrap()
            .contains(&json!(project_id))
    );
    let investigation = saved["investigation_id"].as_str().unwrap();
    let exported = successful_output(
        Command::new(binary())
            .arg("--config")
            .arg(&fixture.config)
            .args(["export", project_id, investigation]),
    );
    assert!(String::from_utf8(exported.stdout).unwrap().contains(body));
    assert_eq!(schema_version(&original_db), version);

    let backup = fixture.folder.path().join("legacy-backup");
    let restored = fixture.folder.path().join("legacy-restored");
    run(Command::new(binary())
        .arg("--config")
        .arg(&fixture.config)
        .arg("backup")
        .arg(&backup));
    run(Command::new(binary())
        .arg("restore")
        .arg(&backup)
        .arg(&restored));
    let restored_db = restored.join("context.sqlite3");
    assert_eq!(schema_version(&restored_db), version);
    let restored_config = fixture.folder.path().join("legacy-restored.toml");
    fs::write(
        &restored_config,
        "config_version=1\nprojects_dir='catalog/projects'\nstorage_dir='legacy-restored'\n",
    )
    .unwrap();

    for (config, db) in [
        (&fixture.config, &original_db),
        (&restored_config, &restored_db),
    ] {
        let mut client = Client::start(config).await;
        let opened = client
            .ok(
                "open_reference",
                read(project_id, &saved["page_reference_id"]),
            )
            .await;
        assert_eq!(opened["items"][1]["text"], body);
        if let Some(previous_ticket) = &previous_ticket {
            let tickets = client
                .ok(
                    "search_context",
                    json!({"action":"list_tickets","project_id":project_id}),
                )
                .await;
            assert_eq!(items(&tickets), std::slice::from_ref(previous_ticket));
        }
        let created = client
            .ok(
                "record_context",
                ticket(project_id, "UPGRADE-1", "Check the migrated fixture"),
            )
            .await;
        assert_eq!(created["revision"], 1);
        let scope = client
            .ok(
                "record_context",
                json!({
                    "action":"configure_project_search","project_id":project_id,
                    "related_projects":["other"],"shared_context":"other"
                }),
            )
            .await;
        assert_eq!(scope["related_projects"], json!(["other"]));
        assert_eq!(scope["shared_context"], "other");
        client.close().await;
        assert_eq!(schema_version(db), 4);
    }
}

#[tokio::test]
async fn online_backup_includes_wal_and_restores_to_independent_storage() {
    let fixture = Fixture::new();
    let mut original = Client::start(&fixture.config).await;
    let pinned = Connection::open(fixture.folder.path().join("data/context.sqlite3")).unwrap();
    pinned
        .execute_batch("BEGIN; SELECT count(*) FROM entries;")
        .unwrap();
    original
        .ok(
            "record_context",
            json!({
                "action":"create_project","project_id":"wal-project",
                "description":"Synthetic project registered during the WAL read"
            }),
        )
        .await;
    let wal_ticket = original
        .ok(
            "record_context",
            ticket("wal-project", "BACKUP-1", "Check the saved fixture"),
        )
        .await;
    let wal_rule = original
        .ok(
            "record_context",
            json!({
                "action":"save_rule","project_id":"wal-project","scope":"project",
                "rule_id":"backup-validation","text":"Check the saved fixture before restoring production data."
            }),
        )
        .await;
    original
        .ok(
            "record_context",
            json!({
                "action":"configure_project_search","project_id":"wal-project",
                "shared_context":"wal-project","related_projects":["primary"]
            }),
        )
        .await;
    let request = json!({"project_id":"primary","idempotency_key":"wal-fixture","kind":"diagnosis",
        "summary":"WALFixture was captured after the reader started.",
        "evidence":[{"type":"pasted","purpose":"cause","origin":"synthetic stdout","text":"WALFixture diagnostic"}]
    });
    let saved = original.ok("record_context", request).await;
    assert!(
        fs::metadata(fixture.folder.path().join("data/context.sqlite3-wal"))
            .unwrap()
            .len()
            > 32
    );

    let backup = fixture.folder.path().join("backup");
    let restored = fixture.folder.path().join("restored");
    run(Command::new(binary())
        .arg("--config")
        .arg(&fixture.config)
        .arg("backup")
        .arg(&backup));
    run(Command::new(binary())
        .arg("restore")
        .arg(&backup)
        .arg(&restored));
    assert!(
        !Command::new(binary())
            .arg("restore")
            .arg(&backup)
            .arg(&restored)
            .status()
            .unwrap()
            .success()
    );
    let config = fixture.folder.path().join("restored.toml");
    fs::write(
        &config,
        "config_version=1\nprojects_dir='catalog/projects'\nstorage_dir='restored'\n",
    )
    .unwrap();
    let mut other = Client::start(&config).await;
    let projects = other.ok("list_projects", json!({})).await;
    let project = items(&projects)
        .iter()
        .find(|item| item["project_id"] == "wal-project")
        .unwrap();
    assert_eq!(
        project["description"],
        "Synthetic project registered during the WAL read"
    );
    assert_eq!(project["is_shared"], true);
    assert_eq!(project["related_projects"], json!(["primary"]));
    let tickets = other
        .ok(
            "search_context",
            json!({"action":"list_tickets","project_id":"wal-project"}),
        )
        .await;
    assert_eq!(items(&tickets), &[wal_ticket]);
    let rules = other
        .ok(
            "search_context",
            json!({"action":"list_rules","project_id":"wal-project"}),
        )
        .await;
    assert_eq!(items(&rules), &[wal_rule]);
    let hits = other
        .ok(
            "search_context",
            json!({"project_id":"wal-project","query":"WALFixture"}),
        )
        .await;
    assert_eq!(hits["items"][0]["reference_id"], saved["reference_id"]);
    assert_eq!(hits["items"][0]["project_id"], "primary");
    let opened = other
        .ok("open_reference", read("primary", &saved["reference_id"]))
        .await;
    assert_eq!(opened["items"][1]["excerpt"], "WALFixture diagnostic");
    other
        .ok(
            "record_context",
            record("after-restore", "UniqueRestoredFixture observation"),
        )
        .await;
    assert!(
        items(
            &original
                .ok(
                    "search_context",
                    json!({"project_id":"primary","query":"UniqueRestoredFixture"})
                )
                .await
        )
        .is_empty()
    );
    pinned.execute_batch("COMMIT").unwrap();
}
