use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
};

use rusqlite::{OpenFlags, OptionalExtension, Row, TransactionBehavior, params};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    error::{Error, Result},
    page::serialization_error,
    policy::digest,
    storage::{open_database, private_dir},
};

const APPLICATION_ID: i64 = 0x4354_4155;
const SCHEMA_VERSION: i64 = 2;
const TOKEN_PREFIX: &str = "ctxmcp_";
const TOKEN_BYTES: usize = 32;

pub struct Tokens {
    path: PathBuf,
}

#[derive(Serialize)]
pub struct TokenInfo {
    token_id: String,
    device: String,
    created_at: String,
    revoked_at: Option<String>,
    profile_id: Option<String>,
}

#[derive(Clone)]
pub struct Principal {
    pub profile_id: Option<String>,
}

#[derive(Serialize)]
pub struct IssuedToken {
    #[serde(flatten)]
    info: TokenInfo,
    token: String,
}

impl Tokens {
    pub fn open(directory: &Path) -> Result<Self> {
        private_dir(directory, true)?;
        let path = directory.join("https-tokens.sqlite3");
        let mut conn = open_database(
            &path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        )?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let app: i64 = tx.pragma_query_value(None, "application_id", |row| row.get(0))?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        match (app, version) {
            (0, 0)
                if tx.query_row("SELECT count(*) FROM sqlite_schema", [], |row| {
                    row.get::<_, i64>(0)
                })? == 0 =>
            {
                tx.execute_batch(
                    "CREATE TABLE device_tokens (
                       token_id TEXT PRIMARY KEY,
                       device TEXT NOT NULL,
                       token_hash TEXT UNIQUE NOT NULL,
                       created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                       revoked_at TEXT,
                       profile_id TEXT
                     ) STRICT;
                     CREATE UNIQUE INDEX active_device ON device_tokens (device) WHERE revoked_at IS NULL;",
                )?;
                tx.pragma_update(None, "application_id", APPLICATION_ID)?;
                tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            }
            (APPLICATION_ID, 1) => {
                tx.execute("ALTER TABLE device_tokens ADD COLUMN profile_id TEXT", [])?;
                tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            }
            (APPLICATION_ID, SCHEMA_VERSION) => {}
            _ => {
                return Err(Error::new(
                    "TOKEN_STORAGE_UNSUPPORTED",
                    "The HTTPS token store has an unsupported schema.",
                ));
            }
        }
        tx.commit()?;
        Ok(Self { path })
    }

    pub fn create(&self, device: &str, profile: Option<&str>) -> Result<IssuedToken> {
        if device.is_empty()
            || device.len() > 48
            || !device.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
            })
        {
            return Err(Error::invalid(
                "Use 1 to 48 lowercase letters, digits, hyphens or underscores for the device name.",
            ));
        }
        let mut secret = [0; TOKEN_BYTES];
        getrandom::fill(&mut secret)
            .map_err(|_| Error::new("RANDOMNESS_UNAVAILABLE", "Could not generate a token."))?;
        let mut token = String::from(TOKEN_PREFIX);
        for byte in secret {
            write!(token, "{byte:02x}").map_err(|_| serialization_error())?;
        }

        let mut conn = open_database(&self.path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let info = tx
            .query_row(
                "INSERT INTO device_tokens (token_id, device, token_hash, profile_id)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(device) WHERE revoked_at IS NULL DO NOTHING
             RETURNING token_id, device, created_at, revoked_at, profile_id",
                params![
                    Uuid::new_v4().to_string(),
                    device,
                    digest(token.as_bytes()),
                    profile
                ],
                token_info,
            )
            .optional()?
            .ok_or_else(|| {
                Error::new(
                    "TOKEN_ALREADY_EXISTS",
                    "This device already has an active token.",
                )
            })?;
        tx.commit()?;
        Ok(IssuedToken { info, token })
    }

    pub fn list(&self) -> Result<Vec<TokenInfo>> {
        let conn = open_database(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut query = conn.prepare(
            "SELECT token_id, device, created_at, revoked_at, profile_id
             FROM device_tokens ORDER BY device, created_at, token_id",
        )?;
        let tokens = query
            .query_map([], token_info)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(tokens)
    }

    pub fn revoke(&self, id: Uuid) -> Result<TokenInfo> {
        let mut conn = open_database(&self.path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let info = tx.query_row(
            "UPDATE device_tokens SET revoked_at=coalesce(revoked_at, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
             WHERE token_id=?1 RETURNING token_id, device, created_at, revoked_at, profile_id",
            [id.to_string()], token_info,
        ).optional()?.ok_or_else(|| Error::new("TOKEN_NOT_FOUND", "No device token has that ID."))?;
        tx.commit()?;
        Ok(info)
    }

    pub fn principal(&self, token_hash: &str) -> Result<Option<Principal>> {
        let conn = open_database(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(conn
            .query_row(
                "SELECT profile_id FROM device_tokens WHERE token_hash=?1 AND revoked_at IS NULL",
                [token_hash],
                |row| {
                    Ok(Principal {
                        profile_id: row.get(0)?,
                    })
                },
            )
            .optional()?)
    }
}

pub fn hash_if_valid(token: &str) -> Option<String> {
    let secret = token.strip_prefix(TOKEN_PREFIX)?;
    if secret.len() == TOKEN_BYTES * 2 && secret.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Some(digest(token.as_bytes()));
    }
    None
}

fn token_info(row: &Row<'_>) -> rusqlite::Result<TokenInfo> {
    Ok(TokenInfo {
        token_id: row.get(0)?,
        device: row.get(1)?,
        created_at: row.get(2)?,
        revoked_at: row.get(3)?,
        profile_id: row.get(4)?,
    })
}
