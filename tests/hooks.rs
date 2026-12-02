#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, UNIX_EPOCH},
};

use reqwest::StatusCode;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Child,
    time::timeout,
};

const BIN: &str = env!("CARGO_BIN_EXE_context-mcp");

fn cli(config: &Path, args: &[&str]) -> Value {
    let result = Command::new(BIN)
        .arg("--config")
        .arg(config)
        .args(args)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

async fn serve(config: &Path) -> (Child, String) {
    let mut child = tokio::process::Command::new(BIN)
        .arg("--config")
        .arg(config)
        .args([
            "serve-http",
            "--listen",
            "127.0.0.1:0",
            "--host",
            "127.0.0.1",
        ])
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(child.stderr.take().unwrap()).lines();
    let ready = timeout(Duration::from_secs(10), stderr.next_line())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let address = ready.strip_prefix("HTTP listening on ").expect(&ready);
    (child, format!("http://{address}/mcp"))
}

async fn hook(cwd: &Path, client: &str, endpoint: &str, token: &str, input: Value) -> Value {
    run_hook(cwd, &[client], endpoint, token, input).await
}

async fn run_hook(cwd: &Path, args: &[&str], endpoint: &str, token: &str, input: Value) -> Value {
    let mut process = tokio::process::Command::new(BIN);
    let mut child = process
        .arg("hook")
        .args(args)
        .current_dir(cwd)
        .env("CONTEXT_MCP_URL", endpoint)
        .env("CONTEXT_MCP_TOKEN", token)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(input.to_string().as_bytes()).await.unwrap();
    drop(pipe);
    let result = timeout(Duration::from_secs(12), child.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

#[tokio::test]
async fn personal_memory_follows_the_profile_without_leaking_into_project_context() {
    let root = tempfile::tempdir().unwrap();
    let demo = root.path().join("demo");
    assert!(
        Command::new(BIN)
            .arg("demo")
            .arg(&demo)
            .output()
            .unwrap()
            .status
            .success()
    );
    let config = demo.join("catalog.toml");
    let legacy = format!("ctxmcp_{}", "a".repeat(64));
    let database = rusqlite::Connection::open(demo.join("storage/https-tokens.sqlite3")).unwrap();
    database
        .execute_batch(
            "PRAGMA application_id=0x43544155;
         PRAGMA user_version=1;
         CREATE TABLE device_tokens (
             token_id TEXT PRIMARY KEY, device TEXT NOT NULL, token_hash TEXT UNIQUE NOT NULL,
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
             revoked_at TEXT
         ) STRICT;
         CREATE UNIQUE INDEX active_device ON device_tokens (device) WHERE revoked_at IS NULL;",
        )
        .unwrap();
    database.execute(
        "INSERT INTO device_tokens (token_id, device, token_hash) VALUES ('old-id', 'legacy', ?1)",
        // Hash stored by version 1 for the synthetic token above.
        ["9f359c8fc4cfcf67d17d352044e249717cf6fd5208ef07990f38fc3c97e7f7af"],
    ).unwrap();
    drop(database);

    cli(&config, &["personal", "create", "profile-example"]);
    cli(&config, &["personal", "create", "other", "--empty"]);
    let notebook = cli(
        &config,
        &[
            "token",
            "create",
            "notebook",
            "--profile",
            "profile-example",
        ],
    );
    let desktop = cli(
        &config,
        &["token", "create", "desktop", "--profile", "profile-example"],
    );
    let other = cli(&config, &["token", "create", "other", "--profile", "other"]);
    assert_eq!(notebook["profile_id"], "profile-example");
    let notebook_token = notebook["token"].as_str().unwrap();
    let desktop_token = desktop["token"].as_str().unwrap();
    let other_token = other["token"].as_str().unwrap();
    let (mut server, endpoint) = serve(&config).await;

    let mut set = tokio::process::Command::new(BIN)
        .args(["personal", "set", "estilo", "preference"])
        .env("CONTEXT_MCP_URL", &endpoint)
        .env("CONTEXT_MCP_TOKEN", notebook_token)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let private_note = "prefiro exemplos com um cenário observável";
    set.stdin
        .take()
        .unwrap()
        .write_all(private_note.as_bytes())
        .await
        .unwrap();
    let saved = set.wait_with_output().await.unwrap();
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&saved.stdout).unwrap()["id"],
        "estilo"
    );

    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let personal_url = endpoint.replace("/mcp", "/personal-memory");
    let agent_url = endpoint.replace("/mcp", "/agent-context");
    for (id, kind, language, project, text) in [
        (
            "observacao",
            "learning",
            None,
            None,
            "aprendizado privado confirmado",
        ),
        (
            "verificar-fixture",
            "minimum_requirement",
            Some("rust"),
            Some("sample-app"),
            "exigência privada da fixture",
        ),
    ] {
        client.post(&personal_url).bearer_auth(desktop_token).json(&json!({
            "action": "set",
            "entry": {"id": id, "kind": kind, "language": language, "project_id": project, "text": text}
        })).send().await.unwrap().error_for_status().unwrap();
    }
    let list = json!({"action":"list"});
    for (token, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(legacy.as_str()), StatusCode::FORBIDDEN),
    ] {
        let request = client.post(&personal_url).json(&list);
        let request = match token {
            Some(token) => request.bearer_auth(token),
            None => request,
        };
        assert_eq!(request.send().await.unwrap().status(), status);
    }
    let listing = client
        .post(&personal_url)
        .bearer_auth(other_token)
        .json(&list)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(listing["entries"], json!([]));
    for url in [&personal_url, &agent_url] {
        let action = if url == &personal_url { "list" } else { "load" };
        let response = client
            .post(url)
            .bearer_auth(other_token)
            .json(&json!({"action": action, "profile_id": "profile-example"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }
    let previous = client
        .post(&agent_url)
        .bearer_auth(&legacy)
        .json(&json!({"action":"load","project_id":"sample-app"}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert!(previous.get("personal").is_none());
    assert!(!previous["rules"].as_array().unwrap().is_empty());

    let unknown = root.path().join("unknown");
    fs::create_dir_all(unknown.join(".git")).unwrap();
    fs::create_dir(unknown.join("src")).unwrap();
    fs::write(unknown.join("Cargo.toml"), "").unwrap();
    let loaded = hook(
        &unknown.join("src"),
        "codex",
        &endpoint,
        desktop_token,
        codex("UserPromptSubmit", "trabalhar no repositório sem cadastro"),
    )
    .await;
    let text = loaded["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    for expected in [
        private_note,
        "aprendizado privado confirmado",
        "legibilidade",
        "arquitetura-rust",
        "verificacao",
    ] {
        assert!(text.contains(expected), "{expected}");
    }
    assert!(!text.contains("arquitetura-typescript"));
    assert!(!text.contains("exigência privada da fixture"));
    assert!(text.contains("validacao-da-entrada"));

    let local = workspace(root.path(), "fixture", "sample-app");
    fs::write(
        local.join(".context-mcp.toml"),
        "project_id='sample-app'\nlanguages=['rust']\n",
    )
    .unwrap();
    let resumed = hook(
        &local,
        "codex",
        &endpoint,
        desktop_token,
        json!({"hook_event_name":"SessionStart","session_id":"codex-session","source":"compact"}),
    )
    .await;
    let restored = &resumed["hookSpecificOutput"];
    assert_eq!(restored["hookEventName"], "SessionStart");
    let text = restored["additionalContext"].as_str().unwrap();
    assert!(text.contains(private_note));
    assert!(text.contains("caminho-de-configuracao"));
    assert!(text.contains("include_timeline=false"));

    let mut start = cursor("sessionStart", "");
    start["workspace_roots"] = json!([&local]);
    let started = run_hook(
        root.path(),
        &["cursor", "--user"],
        &endpoint,
        notebook_token,
        start,
    )
    .await;
    let text = started["additional_context"].as_str().unwrap();
    assert!(text.contains(private_note));
    assert!(text.contains("exigência privada da fixture"));
    assert!(text.contains("caminho-de-configuracao"));
    let generated =
        fs::read_to_string(local.join(".cursor/rules/context-mcp.generated.mdc")).unwrap();
    assert!(generated.contains("caminho-de-configuracao"));
    assert!(generated.contains("search_context") && generated.contains("record_context"));
    assert!(!generated.contains(private_note));
    assert!(!generated.contains("exigência privada da fixture"));

    let mut start = cursor("sessionStart", "");
    start["workspace_roots"] = json!([&unknown]);
    let started = run_hook(
        root.path(),
        &["cursor", "--user"],
        &endpoint,
        desktop_token,
        start,
    )
    .await;
    assert!(
        started["additional_context"]
            .as_str()
            .unwrap()
            .contains(private_note)
    );
    assert!(!unknown.join(".cursor").exists());

    let backup = root.path().join("backup");
    cli(&config, &["backup", backup.to_str().unwrap()]);
    assert!(!backup.join("personal").exists());

    cli(
        &config,
        &["token", "revoke", notebook["token_id"].as_str().unwrap()],
    );
    assert_eq!(
        client
            .post(&personal_url)
            .bearer_auth(notebook_token)
            .json(&list)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let listing = client
        .post(&personal_url)
        .bearer_auth(desktop_token)
        .json(&list)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert!(listing.to_string().contains(private_note));
    server.kill().await.unwrap();
}

fn workspace(parent: &Path, folder: &str, project: &str) -> std::path::PathBuf {
    let path = parent.join(folder);
    fs::create_dir_all(path.join("src")).unwrap();
    fs::write(
        path.join(".context-mcp.toml"),
        format!("project_id='{project}'\n"),
    )
    .unwrap();
    path
}

fn codex(event: &str, prompt: &str) -> Value {
    json!({"hook_event_name":event,"session_id":"codex-session","turn_id":"codex-turn","prompt":prompt})
}

fn cursor(event: &str, prompt: &str) -> Value {
    json!({"hook_event_name":event,"conversation_id":"cursor-session","session_id":"cursor-session","prompt":prompt})
}

#[tokio::test]
async fn a_shared_token_coordinates_separate_workspaces_in_a_managed_project() {
    let root = tempfile::tempdir().unwrap();
    let demo = root.path().join("demo");
    assert!(
        Command::new(BIN)
            .arg("demo")
            .arg(&demo)
            .status()
            .unwrap()
            .success()
    );
    let config = demo.join("catalog.toml");
    let shared = cli(&config, &["token", "create", "shared"]);
    let token = shared["token"].as_str().unwrap();
    let (mut server, endpoint) = serve(&config).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let record = |arguments| {
        let request = client
            .post(&endpoint)
            .bearer_auth(token)
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2025-11-25")
            .json(
                &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                    "name":"record_context", "arguments":arguments
                }}),
            );
        async move {
            let response: Value = request
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .json()
                .await
                .unwrap();
            response["result"]["structuredContent"].clone()
        }
    };
    let created = record(json!({
        "action":"create_project","project_id":"workspace-fixture",
        "description":"Synthetic shared workspace"
    }))
    .await;
    assert_eq!(created["created"], true);
    let mut rule = json!({
        "action":"save_rule","rule_id":"verify-fixture","project_id":"workspace-fixture",
        "scope":"project","text":"Verify the setup before running the fixture."
    });
    assert_eq!(record(rule.clone()).await["revision"], 1);

    let desktop = workspace(root.path(), "desktop", "workspace-fixture");
    let laptop = workspace(root.path(), "laptop", "workspace-fixture");
    let claimed = hook(
        &desktop,
        "codex",
        &endpoint,
        token,
        codex("UserPromptSubmit", "[task:WORK-7] Investigate the report"),
    )
    .await;
    let context = claimed["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(context.contains("workspace-fixture"));
    assert!(context.contains("validacao-da-entrada"));
    assert!(context.contains("correlacao-de-execucoes | v2"));
    assert!(context.contains("verify-fixture | v1"));
    assert!(!context.contains("caminho-de-configuracao"));

    rule["expected_revision"] = json!(1);
    rule["text"] = json!("Review fixtures before closing the ticket.");
    assert_eq!(record(rule.clone()).await["revision"], 2);
    assert_eq!(record(rule.clone()).await["revision"], 2);
    rule["text"] = json!("Stale rule text from another session.");
    assert_eq!(record(rule).await["error"]["code"], "RULE_CHANGED");

    let prompt = cursor("beforeSubmitPrompt", "[task:WORK-7] Review the report");
    let blocked = hook(&laptop, "cursor", &endpoint, token, prompt.clone()).await;
    assert_eq!(blocked["continue"], false);
    hook(&desktop, "codex", &endpoint, token, codex("Stop", "")).await;
    let accepted = hook(&laptop, "cursor", &endpoint, token, prompt).await;
    assert_eq!(accepted["continue"], true);
    let cursor_rules =
        fs::read_to_string(laptop.join(".cursor/rules/context-mcp.generated.mdc")).unwrap();
    assert!(cursor_rules.contains("verify-fixture | v2"));
    assert!(cursor_rules.contains("Review fixtures before closing the ticket."));
    assert!(cursor_rules.contains("action=list_tickets"));
    server.kill().await.unwrap();
}

#[tokio::test]
async fn hooks_load_scoped_rules_and_coordinate_through_authenticated_http() {
    let root = tempfile::tempdir().unwrap();
    let demo = root.path().join("demo");
    assert!(
        Command::new(BIN)
            .arg("demo")
            .arg(&demo)
            .output()
            .unwrap()
            .status
            .success()
    );
    let config = demo.join("catalog.toml");
    let other = workspace(root.path(), "other", "geral");
    let local = workspace(root.path(), "fixture", "sample-app");
    let refused = Command::new(BIN)
        .arg("--config")
        .arg(&config)
        .args([
            "serve-http",
            "--listen",
            "0.0.0.0:0",
            "--host",
            "example.invalid",
        ])
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("LOOPBACK_REQUIRED"));
    let codex_device = cli(&config, &["token", "create", "codex-test"]);
    let cursor_device = cli(&config, &["token", "create", "cursor-test"]);
    let codex_token = codex_device["token"].as_str().unwrap();
    let cursor_token = cursor_device["token"].as_str().unwrap();
    let (mut server, endpoint) = serve(&config).await;

    let agent_endpoint = endpoint.replace("/mcp", "/agent-context");
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let status = client
        .post(agent_endpoint)
        .json(&json!({"project_id":"sample-app","action":"load"}))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let tools: Value = client
        .post(&endpoint)
        .bearer_auth(codex_token)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2025-11-25")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 4);

    let loaded = hook(
        &local.join("src"),
        "codex",
        &endpoint,
        codex_token,
        codex("UserPromptSubmit", "[task:APP-9] revisar configuração"),
    )
    .await;
    let text = loaded["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(text.contains("sample-app"));
    assert!(text.contains("validacao-da-entrada"));
    assert!(text.contains("correlacao-de-execucoes | v2"));
    assert!(text.contains("caminho-de-configuracao"));
    assert!(text.contains("search_context") && text.contains("record_context"));
    assert!(!text.contains(codex_token));

    let start = hook(
        &other,
        "cursor",
        &endpoint,
        cursor_token,
        cursor("sessionStart", ""),
    )
    .await;
    let text = start["additional_context"].as_str().unwrap();
    assert!(text.contains("validacao-da-entrada") && text.contains("correlacao-de-execucoes"));
    assert!(!text.contains("caminho-de-configuracao"));
    let judged = hook(
        &other,
        "cursor",
        &endpoint,
        cursor_token,
        cursor("beforeSubmitPrompt", "[task:app-9] tarefa de outro projeto"),
    )
    .await;
    assert_eq!(judged["continue"], true);

    let blocked = hook(
        &local,
        "cursor",
        &endpoint,
        cursor_token,
        cursor("beforeSubmitPrompt", "[task:app-9] conferir o mesmo ticket"),
    )
    .await;
    assert_eq!(blocked["continue"], false);
    assert!(blocked["user_message"].as_str().unwrap().contains("codex"));
    let stopped = hook(&local, "codex", &endpoint, codex_token, codex("Stop", "")).await;
    assert_eq!(stopped, json!({}));
    let accepted = hook(
        &local,
        "cursor",
        &endpoint,
        cursor_token,
        cursor("beforeSubmitPrompt", "[task:app-9] conferir o mesmo ticket"),
    )
    .await;
    assert_eq!(accepted["continue"], true);
    let cache = local.join(".cursor/rules/context-mcp.generated.mdc");
    let generated = fs::read_to_string(&cache).unwrap();
    assert!(generated.starts_with("---\nalwaysApply: true\n---\n"));
    assert!(generated.contains("caminho-de-configuracao"));
    assert!(generated.contains("search_context") && generated.contains("record_context"));

    let old_mtime = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    fs::OpenOptions::new()
        .write(true)
        .open(&cache)
        .unwrap()
        .set_modified(old_mtime)
        .unwrap();
    let repeated = hook(
        &local,
        "cursor",
        &endpoint,
        cursor_token,
        cursor("beforeSubmitPrompt", "[task:app-9] conferir o mesmo ticket"),
    )
    .await;
    assert_eq!(repeated["continue"], true);
    assert_eq!(fs::metadata(&cache).unwrap().modified().unwrap(), old_mtime);

    hook(
        &local,
        "cursor",
        &endpoint,
        cursor_token,
        cursor("stop", ""),
    )
    .await;
    let first = hook(
        &local,
        "codex",
        &endpoint,
        codex_token,
        codex("UserPromptSubmit", "mesmo   prompt"),
    )
    .await;
    assert!(first["hookSpecificOutput"]["additionalContext"].is_string());
    let duplicate = hook(
        &local,
        "cursor",
        &endpoint,
        cursor_token,
        cursor("beforeSubmitPrompt", "mesmo prompt"),
    )
    .await;
    assert_eq!(duplicate["continue"], false);
    hook(&local, "codex", &endpoint, codex_token, codex("Stop", "")).await;

    fs::write(&cache, "regra do usuário").unwrap();
    let failed = hook(
        &local,
        "cursor",
        &endpoint,
        cursor_token,
        cursor("beforeSubmitPrompt", "[task:cache] atualizar"),
    )
    .await;
    assert_eq!(failed["continue"], false);
    assert_eq!(fs::read_to_string(&cache).unwrap(), "regra do usuário");
    let retry = hook(
        &local,
        "codex",
        &endpoint,
        codex_token,
        codex("UserPromptSubmit", "[task:cache] seguir"),
    )
    .await;
    assert!(retry["hookSpecificOutput"]["additionalContext"].is_string());

    cli(
        &config,
        &[
            "token",
            "revoke",
            codex_device["token_id"].as_str().unwrap(),
        ],
    );
    let revoked = hook(
        &local,
        "codex",
        &endpoint,
        codex_token,
        codex("UserPromptSubmit", "revogado"),
    )
    .await;
    assert_eq!(revoked["decision"], "block");
    assert!(revoked["reason"].as_str().unwrap().contains("revoked"));
    server.kill().await.unwrap();
}
