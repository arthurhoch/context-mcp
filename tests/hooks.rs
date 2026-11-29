#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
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
    let mut process = tokio::process::Command::new(BIN);
    let mut child = process
        .args(["hook", client])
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
    let local = workspace(root.path(), "fixture", "pw-fixture");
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
        .json(&json!({"project_id":"pw-fixture","action":"load"}))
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
        codex("UserPromptSubmit", "[task:PW-9] revisar envio"),
    )
    .await;
    let text = loaded["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(text.contains("pw-fixture"));
    assert!(text.contains("validacao-da-entrada"));
    assert!(text.contains("correlacao-de-execucoes | v2"));
    assert!(text.contains("destinatario-obrigatorio"));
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
    assert!(!text.contains("destinatario-obrigatorio"));
    let judged = hook(
        &other,
        "cursor",
        &endpoint,
        cursor_token,
        cursor("beforeSubmitPrompt", "[task:pw-9] tarefa de outro projeto"),
    )
    .await;
    assert_eq!(judged["continue"], true);

    let blocked = hook(
        &local,
        "cursor",
        &endpoint,
        cursor_token,
        cursor("beforeSubmitPrompt", "[task:pw-9] conferir o mesmo ticket"),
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
        cursor("beforeSubmitPrompt", "[task:pw-9] conferir o mesmo ticket"),
    )
    .await;
    assert_eq!(accepted["continue"], true);
    let cache = local.join(".cursor/rules/context-mcp.generated.mdc");
    let generated = fs::read_to_string(&cache).unwrap();
    assert!(generated.starts_with("---\nalwaysApply: true\n---\n"));
    assert!(generated.contains("destinatario-obrigatorio"));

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
