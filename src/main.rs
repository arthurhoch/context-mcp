mod config;
mod coordination;
mod demo;
mod error;
mod export;
mod hooks;
mod http;
mod index;
mod mcp;
mod memory;
mod model;
mod page;
mod personal;
mod policy;
mod projects;
mod remote;
mod rules;
mod search;
mod source;
mod storage;
mod tickets;
mod tokens;
mod wiki;

use std::{
    io,
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::{Parser, Subcommand};
use serde::Serialize;
use serde_json::json;
use uuid::Uuid;

use crate::{
    config::Catalog,
    error::{Error, Result},
    page::serialization_error,
    source::SourceTree,
    storage::Storage,
    tokens::Tokens,
};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Global TOML for server, token and data management commands.
    #[arg(long, global = true, value_name = "CATALOG")]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Start the MCP server with JSON-RPC over stdio.
    Serve,
    /// Start the native Streamable HTTP server with TLS and device token authentication.
    ServeHttps(http::Options),
    /// Run authenticated HTTP on loopback behind a reverse proxy.
    ServeHttp(http::LocalOptions),
    /// Load business rules and coordinate a Codex or Cursor hook event.
    Hook(hooks::Options),
    /// Manage preferences, learnings and engineering defaults in private memory.
    Personal(personal::Options),
    /// Manage the HTTPS tokens in the catalog's storage directory.
    Token {
        #[command(subcommand)]
        action: TokenCommand,
    },
    /// Validate the catalog and check that configured source roots can be opened.
    Validate,
    /// Build or update one project's lexical index.
    Index {
        project_id: String,
        /// Replace all indexed files for the project in one transaction.
        #[arg(long)]
        rebuild: bool,
    },
    /// Create a synthetic catalog and sample investigations in a new directory.
    Demo { destination: PathBuf },
    /// Export the saved timeline and evidence of one investigation as Markdown to stdout.
    Export {
        project_id: String,
        investigation_id: String,
    },
    /// Write a consistent SQLite snapshot into a new directory.
    Backup { destination: PathBuf },
    /// Restore a snapshot into a new storage directory.
    Restore {
        backup: PathBuf,
        destination: PathBuf,
    },
}

#[derive(Subcommand)]
enum TokenCommand {
    /// Issue one token to a device and print its secret once.
    Create {
        device: String,
        /// Link this device to an existing private profile.
        #[arg(long)]
        profile: Option<String>,
    },
    /// List device token IDs and status.
    List,
    /// Revoke a token by its ID.
    Revoke { token_id: Uuid },
}

#[tokio::main]
async fn main() -> ExitCode {
    match run(Cli::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}: {}", error.code, error.message);
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<()> {
    let config = cli.config.as_deref();
    match cli.command {
        Command::Demo { destination } => print_json(&demo::create(&destination)?),
        Command::Hook(options) => print_json(&hooks::run(config, options).await?),
        Command::Personal(options) => print_json(&personal::run(config, options).await?),
        Command::Restore {
            backup,
            destination,
        } => {
            Storage::restore(&backup, &destination)?;
            print_json(&json!({"storage_dir": destination, "restored": true}))
        }
        command => {
            let catalog = load(config)?;
            if matches!(command, Command::Validate) {
                for project in catalog.projects.values() {
                    SourceTree::open(project).map_err(|error| {
                        Error::new(
                            error.code,
                            format!("Project {}: {}", project.id, error.message),
                        )
                    })?;
                }
                let project_ids: Vec<_> = match Storage::read_if_present(&catalog.storage)? {
                    Some(conn) => projects::list(&conn, &catalog)?
                        .into_iter()
                        .map(|project| project.id.clone())
                        .collect(),
                    None => catalog.projects.keys().cloned().collect(),
                };
                return print_json(&json!({"valid": true, "projects": project_ids}));
            }
            match command {
                Command::Serve => {
                    let storage = Storage::initialize(&catalog.storage)?;
                    mcp::serve(catalog, storage).await
                }
                Command::ServeHttps(options) => http::serve_tls(catalog, options).await,
                Command::ServeHttp(options) => http::serve_local(catalog, options).await,
                Command::Token { action } => {
                    let tokens = Tokens::open(&catalog.storage)?;
                    match action {
                        TokenCommand::Create { device, profile } => {
                            if let Some(profile) = &profile {
                                personal::require_profile(&catalog.storage, profile)?;
                            }
                            print_json(&tokens.create(&device, profile.as_deref())?)
                        }
                        TokenCommand::List => print_json(&tokens.list()?),
                        TokenCommand::Revoke { token_id } => print_json(&tokens.revoke(token_id)?),
                    }
                }
                Command::Index {
                    project_id,
                    rebuild,
                } => {
                    let project = projects::resolve_existing(&catalog, &project_id)?;
                    let storage = Storage::initialize(&catalog.storage)?;
                    print_json(&index::update(&mut storage.connect()?, &project, rebuild)?)
                }
                Command::Backup { destination } => {
                    Storage::backup(&catalog.storage, &destination)?;
                    print_json(&json!({"backup_dir": destination, "backed_up": true}))
                }
                Command::Export {
                    project_id,
                    investigation_id,
                } => {
                    let mut conn = Storage::read_existing(&catalog.storage)?;
                    let view = conn.transaction()?;
                    let project = projects::resolve(&view, &catalog, &project_id)?;
                    export::investigation(
                        &view,
                        &project,
                        &investigation_id,
                        &mut io::stdout().lock(),
                    )
                }
                _ => Err(Error::invalid("Unsupported command.")),
            }
        }
    }
}

fn load(config: Option<&Path>) -> Result<Catalog> {
    let config =
        config.ok_or_else(|| Error::invalid("Pass --config with the global catalog TOML."))?;
    Catalog::load(config)
}

fn print_json(value: &impl Serialize) -> Result<()> {
    let text = serde_json::to_string_pretty(value).map_err(|_| serialization_error())?;
    println!("{text}");
    Ok(())
}
