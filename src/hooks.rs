use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use clap::Args;
use reqwest::{StatusCode, Url, redirect::Policy};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    config::{Catalog, read_toml},
    coordination::{self, Action, AgentContext, Client, Lease, Request},
    error::{Error, Result},
    policy::digest,
    tokens::hash_if_valid,
};

const MAX_HOOK_INPUT: usize = 1024 * 1024;
const MAX_CONTEXT_RESPONSE: usize = 24 * 1024;
const CURSOR_RULE_HEADER: &str =
    "---\nalwaysApply: true\n---\n<!-- Arquivo gerado pelo context-mcp. -->\n";

#[derive(Args)]
pub struct Options {
    /// Client event format.
    #[arg(value_enum)]
    client: Client,
}

#[derive(Deserialize)]
struct HookInput {
    hook_event_name: String,
    session_id: Option<String>,
    conversation_id: Option<String>,
    turn_id: Option<String>,
    prompt: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectBinding {
    project_id: String,
}

enum Event {
    Start,
    Submit,
    Finish,
}

pub async fn run(config: Option<&Path>, options: Options) -> Result<Value> {
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(MAX_HOOK_INPUT as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_HOOK_INPUT {
        return Err(Error::invalid("Hook input exceeds 1 MiB."));
    }
    let input: HookInput =
        serde_json::from_slice(&bytes).map_err(|_| Error::invalid("Invalid client hook input."))?;
    let client = options.client;
    let event = match (client, input.hook_event_name.as_str()) {
        (Client::Codex, "UserPromptSubmit") | (Client::Cursor, "beforeSubmitPrompt") => {
            Event::Submit
        }
        (Client::Cursor, "sessionStart") => Event::Start,
        (Client::Codex, "Stop") | (Client::Cursor, "stop" | "sessionEnd") => Event::Finish,
        _ => return Err(Error::invalid("Unsupported hook event for this client.")),
    };
    match sync(config, client, &event, input).await {
        Ok(value) => Ok(value),
        Err(error) => match event {
            Event::Submit => Ok(block(client, format!("context-mcp: {}", error.message))),
            Event::Start => Ok(
                json!({"additional_context": "context-mcp indisponível. A consulta será repetida antes do envio do prompt."}),
            ),
            Event::Finish => Err(error),
        },
    }
}

async fn sync(
    config: Option<&Path>,
    client: Client,
    event: &Event,
    input: HookInput,
) -> Result<Value> {
    let (workspace, binding) = project_binding(&std::env::current_dir()?)?;
    let owner = if matches!(event, Event::Start) {
        None
    } else {
        let session = match client {
            Client::Codex => input.session_id,
            Client::Cursor => input.conversation_id.or(input.session_id),
        }
        .filter(|id| !id.is_empty() && id.len() <= 256)
        .ok_or_else(|| Error::invalid("The hook must supply a session ID."))?;
        let turn = match client {
            Client::Codex => input.turn_id.unwrap_or_default(),
            Client::Cursor => String::new(),
        };
        Some(digest(
            format!("{}\0{session}\0{turn}", client.name()).as_bytes(),
        ))
    };
    let action = match (event, &owner) {
        (Event::Start, _) => Action::Load,
        (Event::Submit, Some(owner)) => {
            let prompt = input
                .prompt
                .as_deref()
                .ok_or_else(|| Error::invalid("The prompt hook must supply a prompt."))?;
            Action::Claim {
                client,
                owner: owner.clone(),
                task: task_key(prompt)?,
            }
        }
        (Event::Finish, Some(owner)) => Action::Release {
            owner: owner.clone(),
        },
        _ => return Err(Error::invalid("The hook must supply a session ID.")),
    };
    let request = Request {
        project_id: binding.project_id,
        action,
    };
    let context = fetch(config, &request).await?;
    match context.lease {
        Lease::Busy {
            client: owner,
            retry_after_seconds,
        } if matches!(event, Event::Submit) => {
            return Ok(block(
                client,
                format!(
                    "context-mcp: {owner} já reservou esta tarefa em {}. Retome quando terminar ou após {} s.",
                    context.project_id,
                    retry_after_seconds.max(1)
                ),
            ));
        }
        Lease::Released if matches!(event, Event::Finish) => return Ok(json!({})),
        Lease::Ready if matches!(event, Event::Start) => {}
        Lease::Claimed if matches!(event, Event::Submit) => {}
        _ => {
            return Err(Error::new(
                "CONTEXT_RESPONSE_INVALID",
                "The server returned an unexpected hook state.",
            ));
        }
    }
    let rules = render(&context);
    if matches!(client, Client::Cursor)
        && let Err(error) = write_cursor_rule(&workspace, &rules)
    {
        if let Some(owner) = owner {
            let request = Request {
                project_id: request.project_id,
                action: Action::Release { owner },
            };
            let _ = fetch(config, &request).await;
        }
        return Err(error);
    }
    Ok(match client {
        Client::Codex => json!({"hookSpecificOutput":{
            "hookEventName":"UserPromptSubmit","additionalContext":rules
        }}),
        Client::Cursor if matches!(event, Event::Start) => json!({"additional_context":rules}),
        Client::Cursor => json!({"continue":true}),
    })
}

fn project_binding(start: &Path) -> Result<(PathBuf, ProjectBinding)> {
    for ancestor in start.ancestors() {
        let file = ancestor.join(".context-mcp.toml");
        match fs::symlink_metadata(&file) {
            Ok(metadata) if metadata.is_file() => {
                let binding: ProjectBinding = read_toml(&file)?;
                crate::config::valid_id(&binding.project_id)?;
                return Ok((ancestor.to_path_buf(), binding));
            }
            Ok(_) => {
                return Err(Error::invalid(
                    "The .context-mcp.toml binding must be a regular file.",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        if ancestor.join(".git").exists() {
            break;
        }
    }
    Err(Error::invalid(
        "Place a .context-mcp.toml with project_id at the workspace root.",
    ))
}

async fn fetch(config: Option<&Path>, request: &Request) -> Result<AgentContext> {
    if let Some(file) = config {
        return coordination::resolve(&Catalog::load(file)?, request.clone());
    }
    let url = std::env::var("CONTEXT_MCP_URL")
        .map_err(|_| Error::invalid("Set CONTEXT_MCP_URL for the hook process."))?;
    let token = std::env::var("CONTEXT_MCP_TOKEN")
        .map_err(|_| Error::invalid("Set CONTEXT_MCP_TOKEN for the hook process."))?;
    if hash_if_valid(&token).is_none() {
        return Err(Error::invalid(
            "CONTEXT_MCP_TOKEN must contain an issued device token.",
        ));
    }
    let url = context_url(&url)?;
    let unavailable = || {
        Error::new(
            "CONTEXT_UNAVAILABLE",
            "Unable to load the project context. Verify the endpoint and catalog.",
        )
    };
    let builder = reqwest::Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(4));
    let client = if url.scheme() == "http" {
        builder.no_proxy()
    } else {
        builder
    }
    .build()
    .map_err(|_| unavailable())?;
    let mut response = client
        .post(url)
        .bearer_auth(token)
        .json(request)
        .send()
        .await
        .map_err(|_| unavailable())?;
    if response.status() == StatusCode::UNAUTHORIZED {
        return Err(Error::new(
            "CONTEXT_UNAUTHORIZED",
            "The device token is missing, invalid or revoked.",
        ));
    }
    if response.status() != StatusCode::OK {
        return Err(unavailable());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
        if chunk.len() > MAX_CONTEXT_RESPONSE - bytes.len() {
            return Err(unavailable());
        }
        bytes.extend_from_slice(&chunk);
    }
    let context: AgentContext = serde_json::from_slice(&bytes).map_err(|_| unavailable())?;
    if context.project_id != request.project_id {
        return Err(unavailable());
    }
    Ok(context)
}

fn context_url(value: &str) -> Result<Url> {
    let invalid = || {
        Error::invalid(
            "CONTEXT_MCP_URL must be an HTTPS URL ending in /mcp, or an HTTP loopback URL for local use.",
        )
    };
    let url = Url::parse(value).map_err(|_| invalid())?;
    let loopback = url.host_str().is_some_and(|host| {
        host == "localhost"
            || host
                .trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    });
    if !(url.scheme() == "https" || url.scheme() == "http" && loopback)
        || !url.path().ends_with("/mcp")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid());
    }
    url.join("agent-context").map_err(|_| invalid())
}

fn task_key(prompt: &str) -> Result<String> {
    let prompt = prompt.trim();
    if let Some(ticket) = prompt.strip_prefix("[task:") {
        let (key, _) = ticket
            .split_once(']')
            .ok_or_else(|| Error::invalid("Close the [task:ID] coordination marker."))?;
        if key.is_empty()
            || key.len() > 80
            || !key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        {
            return Err(Error::invalid(
                "Use a coordination ID with letters, digits, hyphens, dots or underscores.",
            ));
        }
        return Ok(digest(
            format!("task:{}", key.to_ascii_lowercase()).as_bytes(),
        ));
    }
    let normalized = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        return Err(Error::invalid(
            "A prompt or [task:ID] coordination marker is required.",
        ));
    }
    Ok(digest(format!("prompt:{normalized}").as_bytes()))
}

fn render(context: &AgentContext) -> String {
    let mut text = format!(
        "Context MCP · regras de negócio publicadas para {}\nUse o ID e a versão da regra ao citar a decisão. Se houver conflito, sinalize antes de alterar o comportamento.\n",
        context.project_id
    );
    if context.rules.is_empty() {
        text.push_str("Nenhuma regra de negócio publicada para este projeto.\n");
    }
    for rule in &context.rules {
        text.push_str(&rule.render());
    }
    text
}

fn write_cursor_rule(workspace: &Path, content: &str) -> Result<()> {
    let cursor = workspace.join(".cursor");
    let directory = cursor.join("rules");
    for path in [&cursor, &directory] {
        match fs::create_dir(path) {
            Ok(()) => {}
            Err(error)
                if error.kind() == io::ErrorKind::AlreadyExists
                    && fs::symlink_metadata(path)?.is_dir() => {}
            Err(error) => return Err(error.into()),
        }
    }
    let path = directory.join("context-mcp.generated.mdc");
    let exists = owned_cursor_rule(&path)?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(CURSOR_RULE_HEADER.as_bytes())?;
    file.write_all(content.as_bytes())?;
    let written = if exists {
        file.persist(&path)
    } else {
        match file.persist_noclobber(&path) {
            Err(error)
                if error.error.kind() == io::ErrorKind::AlreadyExists
                    && owned_cursor_rule(&path)? =>
            {
                error.file.persist(&path)
            }
            result => result,
        }
    };
    written.map_err(|error| Error::from(error.error))?;
    Ok(())
}

fn owned_cursor_rule(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            let mut existing = vec![0; CURSOR_RULE_HEADER.len()];
            if fs::File::open(path)?.read_exact(&mut existing).is_err()
                || existing != CURSOR_RULE_HEADER.as_bytes()
            {
                return Err(Error::invalid(
                    "The Cursor rules path already contains a file owned by another tool.",
                ));
            }
            Ok(true)
        }
        Ok(_) => Err(Error::invalid(
            "The Cursor rules path must be a regular file.",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn block(client: Client, reason: String) -> Value {
    match client {
        Client::Codex => json!({"decision":"block","reason":reason}),
        Client::Cursor => json!({"continue":false,"user_message":reason}),
    }
}
