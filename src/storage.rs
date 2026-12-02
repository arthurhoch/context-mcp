use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};

use crate::{
    error::{Error, Result},
    projects, rules, tickets,
};

const DB_FILE: &str = "context.sqlite3";
const APPLICATION_ID: i64 = 0x4354_584D;
pub(crate) const LEGACY_SCHEMA_VERSION: i64 = 1;
const PROJECTS_SCHEMA_VERSION: i64 = 2;
pub(crate) const MANAGED_KNOWLEDGE_SCHEMA_VERSION: i64 = 3;
pub(crate) const PROJECT_SEARCH_SCHEMA_VERSION: i64 = 4;
const BUSY_WAIT: Duration = Duration::from_secs(3);

#[derive(Clone)]
pub struct Storage {
    path: PathBuf,
}

impl Storage {
    pub fn initialize(directory: &Path) -> Result<Self> {
        private_dir(directory, true)?;
        let storage = Self {
            path: directory.join(DB_FILE),
        };
        let mut conn = storage
            .connect_with(OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)?;
        let deadline = Instant::now() + BUSY_WAIT;
        loop {
            match initialize(&mut conn) {
                Err(error) if error.retryable && Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(25))
                }
                result => {
                    result?;
                    return Ok(storage);
                }
            }
        }
    }

    pub fn connect(&self) -> Result<Connection> {
        self.connect_with(OpenFlags::SQLITE_OPEN_READ_WRITE)
    }

    pub fn read_existing(directory: &Path) -> Result<Connection> {
        let storage = Self {
            path: directory.join(DB_FILE),
        };
        let conn = storage.connect_with(OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        verify_header(&conn)?;
        Ok(conn)
    }

    pub fn read_if_present(directory: &Path) -> Result<Option<Connection>> {
        match fs::symlink_metadata(directory.join(DB_FILE)) {
            Ok(_) => Self::read_existing(directory).map(Some),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn connect_with(&self, flags: OpenFlags) -> Result<Connection> {
        open_database(&self.path, flags)
    }

    pub fn backup(directory: &Path, destination: &Path) -> Result<()> {
        let storage = Self {
            path: directory.join(DB_FILE),
        };
        let conn = storage.connect()?;
        verify_header(&conn)?;
        snapshot(&conn, destination)
    }

    pub fn restore(source: &Path, destination: &Path) -> Result<()> {
        let conn = Self::read_existing(source)?;
        let integrity: String =
            conn.query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))?;
        if integrity != "ok" {
            return Err(Error::new(
                "STORAGE_ERROR",
                "Backup failed the SQLite integrity check.",
            ));
        }
        snapshot(&conn, destination)
    }
}

pub fn open_database(path: &Path, flags: OpenFlags) -> Result<Connection> {
    if let Ok(metadata) = fs::symlink_metadata(path)
        && !metadata.is_file()
    {
        return Err(Error::new(
            "STORAGE_ERROR",
            "Storage requires a regular SQLite file.",
        ));
    }
    let conn = Connection::open_with_flags(path, flags)?;
    conn.busy_timeout(BUSY_WAIT)?;
    conn.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL; PRAGMA temp_store=MEMORY;",
    )?;
    Ok(conn)
}

fn initialize(conn: &mut Connection) -> Result<()> {
    {
        let transaction = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let app: i64 = transaction.pragma_query_value(None, "application_id", |row| row.get(0))?;
        let version = schema_version(&transaction)?;
        match (app, version) {
            (0, 0)
                if transaction.query_row("SELECT count(*) FROM sqlite_schema", [], |row| {
                    row.get::<_, i64>(0)
                })? == 0 =>
            {
                transaction.execute_batch(include_str!("schema.sql"))?;
                transaction.pragma_update(None, "application_id", APPLICATION_ID)?;
            }
            (APPLICATION_ID, LEGACY_SCHEMA_VERSION..=PROJECT_SEARCH_SCHEMA_VERSION) => {}
            _ => return Err(incompatible()),
        }
        if version < PROJECTS_SCHEMA_VERSION {
            transaction.execute_batch(projects::SCHEMA)?;
        }
        if version < MANAGED_KNOWLEDGE_SCHEMA_VERSION {
            transaction.execute_batch(rules::SCHEMA)?;
            transaction.execute_batch(tickets::SCHEMA)?;
        }
        if version < PROJECT_SEARCH_SCHEMA_VERSION {
            transaction.execute_batch(projects::SEARCH_SCHEMA)?;
            transaction.pragma_update(None, "user_version", PROJECT_SEARCH_SCHEMA_VERSION)?;
        }
        transaction.commit()?;
    }

    let journal: String = conn.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
    if journal != "wal" {
        let switched: String = conn.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))?;
        if switched != "wal" {
            return Err(Error::new(
                "STORAGE_ERROR",
                "Storage requires WAL support on a local filesystem.",
            ));
        }
    }
    Ok(())
}

fn verify_header(conn: &Connection) -> Result<()> {
    let app: i64 = conn.pragma_query_value(None, "application_id", |row| row.get(0))?;
    if app != APPLICATION_ID
        || !matches!(
            schema_version(conn)?,
            LEGACY_SCHEMA_VERSION..=PROJECT_SEARCH_SCHEMA_VERSION
        )
    {
        return Err(incompatible());
    }
    Ok(())
}

pub(crate) fn schema_version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.pragma_query_value(None, "user_version", |row| row.get(0))
}

fn incompatible() -> Error {
    Error::new(
        "SCHEMA_UNSUPPORTED",
        "Storage is not a supported context-mcp database.",
    )
}

fn snapshot(conn: &Connection, destination: &Path) -> Result<()> {
    let path = destination.join(DB_FILE);
    let name = path
        .to_str()
        .ok_or_else(|| Error::invalid("Backup and restore paths must be Unicode."))?;
    private_dir(destination, false)?;
    if let Err(error) = conn.execute("VACUUM INTO ?1", params![name]) {
        let _ = fs::remove_file(path);
        let _ = fs::remove_dir(destination);
        return Err(error.into());
    }
    // VACUUM INTO can finish without an explicit fsync of its output.
    fs::OpenOptions::new().write(true).open(path)?.sync_all()?;
    #[cfg(unix)]
    {
        fs::File::open(destination)?.sync_all()?;
        fs::File::open(
            destination
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new(".")),
        )?
        .sync_all()?;
    }
    Ok(())
}

pub fn private_dir(directory: &Path, recursive: bool) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(recursive);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(directory)?;
    Ok(())
}
