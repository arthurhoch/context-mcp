use std::{
    fs,
    io::{self, Read},
    path::Path,
};

use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};

use crate::{
    config::{Catalog, valid_id},
    error::{Error, Result},
    policy::check_text,
    projects, remote,
    storage::{open_database, private_dir},
};

const MAX_ENTRY_BYTES: usize = 1_200;
const PAGE_SIZE: usize = 20;
const CONTEXT_BYTES: usize = 8_000;
const MAX_LANGUAGES: usize = 16;

#[derive(clap::Args)]
pub struct Options {
    /// Select a profile for local management with --config. Remote calls use the device token.
    #[arg(long, global = true)]
    profile: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Create a profile on the server. Requires --config.
    Create {
        profile_id: String,
        /// Create a profile without the editable engineering defaults.
        #[arg(long)]
        empty: bool,
    },
    /// Save or replace one entry. Provide its text on stdin.
    Set {
        id: String,
        #[arg(value_enum)]
        kind: Kind,
        #[arg(long)]
        language: Option<String>,
        #[arg(long)]
        project: Option<String>,
    },
    /// List the profile's entries, with an optional pagination cursor.
    List {
        #[arg(long)]
        after: Option<String>,
    },
    /// Delete an entry from the profile.
    Delete { id: String },
}

#[derive(clap::ValueEnum, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Preference,
    Learning,
    Readability,
    Architecture,
    MinimumRequirement,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Preference => "Preferência",
            Self::Learning => "Aprendizado",
            Self::Readability => "Legibilidade",
            Self::Architecture => "Arquitetura",
            Self::MinimumRequirement => "Requisito mínimo",
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Set { entry: Entry },
    List { after: Option<String> },
    Delete { id: String },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    id: String,
    kind: Kind,
    language: Option<String>,
    project_id: Option<String>,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Defaults {
    entries: Vec<Entry>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Reply {
    Created {
        profile_id: String,
    },
    Saved {
        id: String,
    },
    Entries {
        entries: Vec<Entry>,
        next_after: Option<String>,
    },
    Deleted {
        deleted: bool,
    },
}

#[derive(Deserialize, Serialize)]
pub struct Context {
    entries: Vec<Entry>,
    has_more: bool,
}

impl Context {
    pub fn render(&self) -> String {
        let mut text = String::from(concat!(
            "\nContext MCP · memória pessoal privada\n",
            "Aplique preferências e padrões compatíveis com as instruções do projeto e do usuário. ",
            "Para o mesmo assunto, prefira a entrada mais específica. ",
            "Use aprendizados como referência e valide se ainda se aplicam. ",
            "Preserve o conteúdo privado ao escrever no repositório ou publicar.\n",
            "Quando o usuário pedir para guardar um item nesta memória, use `context-mcp personal set` ",
            "com o texto pela entrada padrão e escolha um novo ID ou o ID que ele pediu para atualizar.\n",
            "Na instalação local, use o mesmo `--config` e `--profile` do hook.\n",
        ));
        for entry in &self.entries {
            use std::fmt::Write as _;
            let language = entry.language.as_deref().unwrap_or("todas as linguagens");
            let project = entry.project_id.as_deref().unwrap_or("todos os projetos");
            let content = entry.text.trim().replace('\n', "\n  ");
            let _ = writeln!(
                text,
                "- {} | {} | {language} | {project}\n  {content}",
                entry.kind.label(),
                entry.id,
            );
        }
        if self.has_more {
            text.push_str("Consulte os demais itens com `context-mcp personal list`.\n");
        }
        text
    }
}

pub async fn run(config: Option<&Path>, options: Options) -> Result<Reply> {
    let request = match options.command {
        Command::Create { profile_id, empty } => {
            if options.profile.is_some() {
                return Err(Error::invalid(
                    "Pass the new profile ID as a positional argument.",
                ));
            }
            let catalog = crate::load(config)?;
            return create(&catalog, profile_id, empty);
        }
        Command::Set {
            id,
            kind,
            language,
            project,
        } => {
            let mut text = String::new();
            io::stdin()
                .lock()
                .take(MAX_ENTRY_BYTES as u64 + 1)
                .read_to_string(&mut text)?;
            check_text(&text, MAX_ENTRY_BYTES, "personal memory text")?;
            Request::Set {
                entry: Entry {
                    id,
                    kind,
                    language,
                    project_id: project,
                    text: text.trim().to_owned(),
                },
            }
        }
        Command::List { after } => Request::List { after },
        Command::Delete { id } => Request::Delete { id },
    };
    match (config, options.profile) {
        (Some(file), Some(profile)) => execute(&Catalog::load(file)?, &profile, request),
        (None, None) => remote::post("personal-memory", &request).await,
        _ => Err(Error::invalid(
            "Use --config and --profile together for local access.",
        )),
    }
}

fn create(catalog: &Catalog, profile_id: String, empty: bool) -> Result<Reply> {
    validate_id(&profile_id)?;
    let defaults = if empty {
        Vec::new()
    } else {
        toml::from_str::<Defaults>(include_str!("../examples/personal-defaults.toml"))
            .map_err(|_| {
                Error::new(
                    "DEFAULTS_INVALID",
                    "The bundled personal defaults are invalid.",
                )
            })?
            .entries
    };
    let mut conn = connect(&catalog.storage, true)?;
    let transaction = conn.transaction()?;
    let created = transaction.execute(
        "INSERT INTO profiles (id) VALUES (?1) ON CONFLICT(id) DO NOTHING",
        [&profile_id],
    )?;
    if created == 0 {
        return Err(Error::new("PROFILE_EXISTS", "This profile already exists."));
    }
    for entry in defaults {
        save_entry(catalog, &transaction, &profile_id, &entry)?;
    }
    transaction.commit()?;
    Ok(Reply::Created { profile_id })
}

pub fn require_profile(storage: &Path, profile: &str) -> Result<()> {
    validate_id(profile)?;
    ensure_profile(&connect(storage, false)?, profile)
}

fn ensure_profile(conn: &Connection, profile: &str) -> Result<()> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM profiles WHERE id=?1)",
        [profile],
        |row| row.get(0),
    )?;
    if !exists {
        return Err(profile_missing());
    }
    Ok(())
}

pub fn execute(catalog: &Catalog, profile: &str, request: Request) -> Result<Reply> {
    let conn = connect(&catalog.storage, false)?;
    ensure_profile(&conn, profile)?;
    match request {
        Request::Set { entry } => {
            save_entry(catalog, &conn, profile, &entry)?;
            Ok(Reply::Saved { id: entry.id })
        }
        Request::List { after } => {
            if let Some(after) = &after {
                validate_id(after)?;
            }
            let mut query = conn.prepare(
                "SELECT id, kind, language, project_id, text FROM entries
                 WHERE profile_id=?1 AND id>?2 ORDER BY id LIMIT ?3",
            )?;
            let mut entries: Vec<_> = query
                .query_map(
                    params![
                        profile,
                        after.as_deref().unwrap_or(""),
                        (PAGE_SIZE + 1) as i64
                    ],
                    read_entry,
                )?
                .collect::<rusqlite::Result<_>>()?;
            let next_after = if entries.len() > PAGE_SIZE {
                entries.pop();
                entries.last().map(|entry| entry.id.clone())
            } else {
                None
            };
            Ok(Reply::Entries {
                entries,
                next_after,
            })
        }
        Request::Delete { id } => {
            validate_id(&id)?;
            let deleted = conn.execute(
                "DELETE FROM entries WHERE profile_id=?1 AND id=?2",
                params![profile, id],
            )? != 0;
            Ok(Reply::Deleted { deleted })
        }
    }
}

fn save_entry(catalog: &Catalog, conn: &Connection, profile: &str, entry: &Entry) -> Result<()> {
    validate_id(&entry.id)?;
    if let Some(language) = &entry.language {
        validate_id(language)?;
    }
    if let Some(project_id) = &entry.project_id {
        projects::resolve_existing(catalog, project_id)?;
    }
    check_text(&entry.text, MAX_ENTRY_BYTES, "personal memory text")?;
    conn.execute(
        "INSERT INTO entries (profile_id, id, kind, language, project_id, text)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(profile_id, id) DO UPDATE SET
             kind=excluded.kind, language=excluded.language, project_id=excluded.project_id,
             text=excluded.text, updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')",
        params![
            profile,
            entry.id,
            kind_name(entry.kind),
            entry.language,
            entry.project_id,
            entry.text.trim()
        ],
    )?;
    Ok(())
}

pub fn validate_languages(languages: &[String]) -> Result<()> {
    if languages.len() > MAX_LANGUAGES {
        return Err(Error::invalid("Select at most 16 languages."));
    }
    languages
        .iter()
        .try_for_each(|language| validate_id(language))
}

pub fn context(
    storage: &Path,
    profile: &str,
    project: Option<&str>,
    languages: &[String],
) -> Result<Context> {
    let conn = connect(storage, false)?;
    ensure_profile(&conn, profile)?;
    let selection =
        serde_json::to_string(languages).map_err(|_| crate::page::serialization_error())?;
    let mut query = conn.prepare(
        "SELECT id, kind, language, project_id, text FROM entries
         WHERE profile_id=?1
           AND (project_id IS NULL OR project_id=?2)
           AND (language IS NULL OR language IN (SELECT value FROM json_each(?3)))
         ORDER BY kind='learning', project_id IS NULL, language IS NULL, updated_at DESC, id",
    )?;
    let mut rows = query.query(params![profile, project, selection])?;
    let mut entries = Vec::new();
    let mut remaining = CONTEXT_BYTES;
    while let Some(row) = rows.next()? {
        let entry = read_entry(row)?;
        let bytes = entry.text.len()
            + entry.text.bytes().filter(|byte| *byte == b'\n').count() * 2
            + entry.id.len()
            + entry.project_id.as_ref().map_or(0, String::len)
            + entry.language.as_ref().map_or(0, String::len)
            + 100;
        if bytes > remaining {
            return Ok(Context {
                entries,
                has_more: true,
            });
        }
        remaining -= bytes;
        entries.push(entry);
    }
    Ok(Context {
        entries,
        has_more: false,
    })
}

fn connect(storage: &Path, create: bool) -> Result<Connection> {
    let directory = storage.join("personal");
    if create {
        private_dir(&directory, true)?;
    }
    let metadata = fs::symlink_metadata(&directory).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            profile_missing()
        } else {
            Error::from(error)
        }
    })?;
    if !metadata.is_dir() {
        return Err(Error::new(
            "STORAGE_ERROR",
            "Personal storage requires a private directory.",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(Error::new(
                "STORAGE_ERROR",
                "Personal storage must deny access to group and others.",
            ));
        }
    }
    let path = directory.join("personal.sqlite3");
    if !create && !path.try_exists()? {
        return Err(profile_missing());
    }
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE;
    if create {
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    let conn = open_database(&path, flags)?;
    if create {
        conn.execute_batch(
            "BEGIN IMMEDIATE;
             CREATE TABLE IF NOT EXISTS profiles (id TEXT PRIMARY KEY) STRICT;
             CREATE TABLE IF NOT EXISTS entries (
                 profile_id TEXT NOT NULL REFERENCES profiles(id),
                 id TEXT NOT NULL,
                 kind TEXT NOT NULL,
                 language TEXT,
                 project_id TEXT,
                 text TEXT NOT NULL,
                 updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                 PRIMARY KEY (profile_id, id)
             ) STRICT;
             COMMIT;",
        )?;
    }
    Ok(conn)
}

fn validate_id(id: &str) -> Result<()> {
    valid_id(id).map_err(|error| Error::invalid(error.message))
}

fn profile_missing() -> Error {
    Error::new(
        "PROFILE_NOT_FOUND",
        "No personal memory profile is available.",
    )
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Preference => "preference",
        Kind::Learning => "learning",
        Kind::Readability => "readability",
        Kind::Architecture => "architecture",
        Kind::MinimumRequirement => "minimum_requirement",
    }
}

fn read_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<Entry> {
    let kind = match row.get_ref(1)?.as_str()? {
        "preference" => Kind::Preference,
        "learning" => Kind::Learning,
        "readability" => Kind::Readability,
        "architecture" => Kind::Architecture,
        "minimum_requirement" => Kind::MinimumRequirement,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    Ok(Entry {
        id: row.get(0)?,
        kind,
        language: row.get(2)?,
        project_id: row.get(3)?,
        text: row.get(4)?,
    })
}
