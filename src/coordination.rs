use std::path::Path;

use rusqlite::{OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::{
    config::Catalog,
    error::{Error, Result},
    personal, projects,
    rules::{self, Rule},
    storage::{open_database, private_dir},
};

const LEASE_SECONDS: i64 = 30 * 60;

#[derive(Clone, Copy, Deserialize, Serialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum Client {
    Codex,
    Cursor,
}

impl Client {
    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Cursor => "cursor",
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Request {
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    #[serde(flatten)]
    pub action: Action,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Load {},
    Claim {
        client: Client,
        owner: String,
        task: String,
    },
    Release {
        owner: String,
    },
}

#[derive(Deserialize, Serialize)]
pub struct AgentContext {
    pub project_id: Option<String>,
    pub rules: Vec<Rule>,
    pub lease: Lease,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub personal: Option<personal::Context>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Lease {
    Ready,
    Claimed,
    Busy {
        client: String,
        retry_after_seconds: i64,
    },
    Released,
}

pub fn resolve(catalog: &Catalog, request: Request, profile: Option<&str>) -> Result<AgentContext> {
    let project_id = request.project_id.as_deref();
    let rules = if matches!(request.action, Action::Release { .. }) {
        if let Some(id) = project_id {
            projects::resolve_existing(catalog, id)?;
        }
        Vec::new()
    } else {
        rules::for_hook(catalog, project_id)?
    };
    personal::validate_languages(&request.languages)?;
    let personal = match (profile, &request.action) {
        (
            Some(profile),
            Action::Load {}
            | Action::Claim {
                client: Client::Codex,
                ..
            },
        ) => Some(personal::context(
            &catalog.storage,
            profile,
            request.project_id.as_deref(),
            &request.languages,
        )?),
        _ => None,
    };
    let lease = match request.action {
        Action::Load {} => Lease::Ready,
        Action::Claim {
            client,
            owner,
            task,
        } => {
            validate_key(&owner)?;
            validate_key(&task)?;
            match project_id {
                Some(id) => claim(&catalog.storage, id, client, &owner, &task)?,
                None => Lease::Ready,
            }
        }
        Action::Release { owner } => {
            validate_key(&owner)?;
            if let Some(id) = project_id {
                connect(&catalog.storage)?.execute(
                    "DELETE FROM agent_leases WHERE project_id=?1 AND owner=?2",
                    params![id, owner],
                )?;
            }
            Lease::Released
        }
    };
    let load = matches!(lease, Lease::Ready | Lease::Claimed);
    Ok(AgentContext {
        project_id: request.project_id,
        rules: if load { rules } else { Vec::new() },
        lease,
        personal: if load { personal } else { None },
    })
}

fn claim(
    directory: &Path,
    project: &str,
    client: Client,
    owner: &str,
    task: &str,
) -> Result<Lease> {
    let mut conn = connect(directory)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "DELETE FROM agent_leases WHERE expires_at <= unixepoch()",
        [],
    )?;
    let existing = tx
        .query_row(
            "SELECT client, expires_at - unixepoch() FROM agent_leases
         WHERE project_id=?1 AND task=?2 AND owner<>?3",
            params![project, task, owner],
            |row| {
                Ok(Lease::Busy {
                    client: row.get(0)?,
                    retry_after_seconds: row.get(1)?,
                })
            },
        )
        .optional()?;
    let lease = if let Some(busy) = existing {
        busy
    } else {
        tx.execute(
            "DELETE FROM agent_leases WHERE project_id=?1 AND owner=?2 AND task<>?3",
            params![project, owner, task],
        )?;
        tx.execute(
            "INSERT INTO agent_leases (project_id, task, owner, client, expires_at)
             VALUES (?1, ?2, ?3, ?4, unixepoch() + ?5)
             ON CONFLICT(project_id, task) DO UPDATE SET expires_at=excluded.expires_at",
            params![project, task, owner, client.name(), LEASE_SECONDS],
        )?;
        Lease::Claimed
    };
    tx.commit()?;
    Ok(lease)
}

fn connect(directory: &Path) -> Result<rusqlite::Connection> {
    private_dir(directory, true)?;
    let conn = open_database(
        &directory.join("coordination.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    )?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_leases (
            project_id TEXT NOT NULL,
            task TEXT NOT NULL,
            owner TEXT NOT NULL,
            client TEXT NOT NULL,
            expires_at INTEGER NOT NULL,
            PRIMARY KEY (project_id, task)
        ) STRICT;",
    )?;
    Ok(conn)
}

fn validate_key(key: &str) -> Result<()> {
    if key.len() == 64
        && key
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Ok(());
    }
    Err(Error::invalid(
        "Coordination keys must be lowercase SHA-256 fingerprints.",
    ))
}
