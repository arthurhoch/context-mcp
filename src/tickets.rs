use rusqlite::{
    Connection, OptionalExtension, Row, TransactionBehavior, params,
    types::{FromSql, FromSqlError, FromSqlResult, ValueRef},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    config::Catalog,
    error::{Error, Result},
    policy::check_text,
    projects,
    storage::{MANAGED_KNOWLEDGE_SCHEMA_VERSION, schema_version},
};

pub(crate) const SCHEMA: &str = "CREATE TABLE tickets (
    project_id TEXT NOT NULL,
    ticket_id TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('open', 'in_progress', 'blocked', 'done')),
    revision INTEGER NOT NULL CHECK (revision > 0),
    updated_at TEXT NOT NULL,
    change_seq INTEGER NOT NULL CHECK (change_seq > 0),
    PRIMARY KEY (project_id, ticket_id),
    UNIQUE (project_id, change_seq)
) STRICT;";

#[derive(Clone, Copy, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketStatus {
    Open,
    InProgress,
    Blocked,
    Done,
}

impl TicketStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::InProgress => "in_progress",
            Self::Blocked => "blocked",
            Self::Done => "done",
        }
    }
}

impl FromSql for TicketStatus {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "open" => Ok(Self::Open),
            "in_progress" => Ok(Self::InProgress),
            "blocked" => Ok(Self::Blocked),
            "done" => Ok(Self::Done),
            _ => Err(FromSqlError::InvalidType),
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveTicket {
    /// Exact ID from list_projects.
    pub project_id: String,
    /// ID such as APP-123. IDs are case insensitive and stored in lowercase.
    pub ticket_id: String,
    /// A short description of the ticket, up to 384 bytes.
    pub title: String,
    /// Full description and notes, up to 4,096 bytes. May be empty.
    pub body: String,
    pub status: TicketStatus,
    /// Omit to create a ticket. Use the current revision to replace an existing ticket.
    #[schemars(range(min = 1))]
    pub expected_revision: Option<i64>,
}

#[derive(JsonSchema, Serialize)]
pub struct Ticket {
    pub project_id: String,
    pub ticket_id: String,
    pub title: String,
    pub body: String,
    pub status: TicketStatus,
    pub revision: i64,
    pub updated_at: String,
}

pub fn canonical_id(id: &str) -> Result<String> {
    if id.is_empty()
        || id.len() > 80
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(Error::invalid(
            "Use a ticket ID of 1 to 80 letters, digits, hyphens, dots or underscores.",
        ));
    }
    Ok(id.to_ascii_lowercase())
}

pub fn save(conn: &mut Connection, catalog: &Catalog, request: SaveTicket) -> Result<Ticket> {
    let ticket_id = canonical_id(&request.ticket_id)?;
    check_text(&request.title, 384, "ticket title")?;
    if !request.body.is_empty() {
        check_text(&request.body, 4_096, "ticket body")?;
    }
    if request
        .expected_revision
        .is_some_and(|revision| revision <= 0)
    {
        return Err(Error::invalid("expected_revision must be positive."));
    }

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    projects::resolve(&tx, catalog, &request.project_id)?;
    let existing = find(&tx, &request.project_id, &ticket_id)?;
    let revision = match (existing, request.expected_revision) {
        (Some(current), _)
            if current.title == request.title
                && current.body == request.body
                && current.status == request.status =>
        {
            return Ok(current);
        }
        (Some(current), Some(expected)) if current.revision == expected => {
            current.revision.checked_add(1).ok_or_else(|| {
                Error::new("TICKET_LIMIT", "The ticket revision cannot be increased.")
            })?
        }
        (None, None) => 1,
        _ => {
            return Err(Error::new(
                "TICKET_CHANGED",
                "Read the current ticket before retrying, and pass its revision when updating it.",
            ));
        }
    };

    let change_seq = generation(&tx, &request.project_id)?
        .checked_add(1)
        .ok_or_else(|| Error::new("TICKET_LIMIT", "The ticket sequence cannot be increased."))?;
    let saved = tx.query_row(
        "INSERT INTO tickets (project_id, ticket_id, title, body, status, revision, updated_at, change_seq)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), ?7)
         ON CONFLICT(project_id, ticket_id) DO UPDATE SET
             title=excluded.title, body=excluded.body, status=excluded.status, revision=excluded.revision,
             updated_at=excluded.updated_at, change_seq=excluded.change_seq
         RETURNING project_id, ticket_id, title, body, status, revision, updated_at",
        params![request.project_id, ticket_id, request.title, request.body, request.status.as_str(), revision, change_seq],
        read_row,
    )?;
    tx.commit()?;
    Ok(saved)
}

pub fn list(
    conn: &Connection,
    catalog: &Catalog,
    project_id: &str,
    ticket_id: Option<&str>,
    status: Option<TicketStatus>,
    limit: i64,
    offset: i64,
) -> Result<Vec<Ticket>> {
    projects::resolve(conn, catalog, project_id)?;
    let ticket_id = ticket_id.map(canonical_id).transpose()?;
    if schema_version(conn)? < MANAGED_KNOWLEDGE_SCHEMA_VERSION {
        return Ok(Vec::new());
    }
    if let Some(id) = ticket_id {
        return Ok(find(conn, project_id, &id)?
            .into_iter()
            .filter(|ticket| offset == 0 && status.is_none_or(|status| status == ticket.status))
            .collect());
    }

    let mut statement = conn.prepare(
        "SELECT project_id, ticket_id, title, body, status, revision, updated_at
         FROM tickets WHERE project_id=?1 AND (?2 IS NULL OR status=?2)
         ORDER BY change_seq DESC LIMIT ?3 OFFSET ?4",
    )?;
    let rows = statement.query_map(
        params![project_id, status.map(TicketStatus::as_str), limit, offset],
        read_row,
    )?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn generation(conn: &Connection, project_id: &str) -> Result<i64> {
    if schema_version(conn)? < MANAGED_KNOWLEDGE_SCHEMA_VERSION {
        return Ok(0);
    }
    Ok(conn.query_row(
        "SELECT COALESCE(max(change_seq), 0) FROM tickets WHERE project_id=?1",
        [project_id],
        |row| row.get(0),
    )?)
}

fn find(conn: &Connection, project_id: &str, ticket_id: &str) -> Result<Option<Ticket>> {
    Ok(conn
        .query_row(
            "SELECT project_id, ticket_id, title, body, status, revision, updated_at
             FROM tickets WHERE project_id=?1 AND ticket_id=?2",
            params![project_id, ticket_id],
            read_row,
        )
        .optional()?)
}

fn read_row(row: &Row<'_>) -> rusqlite::Result<Ticket> {
    Ok(Ticket {
        project_id: row.get(0)?,
        ticket_id: row.get(1)?,
        title: row.get(2)?,
        body: row.get(3)?,
        status: row.get(4)?,
        revision: row.get(5)?,
        updated_at: row.get(6)?,
    })
}
