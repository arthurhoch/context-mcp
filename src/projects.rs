use std::{borrow::Cow, collections::BTreeMap};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params, params_from_iter};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    config::{Catalog, MAX_PROJECTS, MAX_RELATED_PROJECTS, Project, valid_id},
    error::{Error, Result},
    memory::stored_json,
    page::serialization_error,
    policy::check_text,
    storage::{LEGACY_SCHEMA_VERSION, PROJECT_SEARCH_SCHEMA_VERSION, Storage, schema_version},
};

pub(crate) const SCHEMA: &str = "CREATE TABLE managed_projects (
    project_id TEXT PRIMARY KEY,
    description TEXT NOT NULL
) STRICT;";

pub(crate) const SEARCH_SCHEMA: &str = "
    CREATE TABLE project_search_settings (
        project_id TEXT PRIMARY KEY,
        related_projects TEXT NOT NULL CHECK(json_valid(related_projects) AND json_type(related_projects)='array')
    ) STRICT;
    CREATE TABLE shared_search_settings (
        singleton INTEGER PRIMARY KEY CHECK(singleton=1),
        project_id TEXT
    ) STRICT;";

#[derive(Serialize, JsonSchema)]
pub struct ProjectCreated {
    pub project_id: String,
    pub description: String,
    pub created: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigureProjectSearch {
    /// Project whose search relationships are being configured.
    pub project_id: String,
    /// Replacement list of direct links, up to 12 projects. Pass [] to clear them.
    pub related_projects: Option<Vec<String>>,
    /// Project to include in searches across the catalog.
    pub shared_context: Option<String>,
    /// Clear the shared context for the whole catalog.
    #[serde(default)]
    pub clear_shared_context: bool,
}

#[derive(Serialize, JsonSchema)]
pub struct ProjectSearchScope {
    pub project_id: String,
    pub shared_context: Option<String>,
    pub related_projects: Vec<String>,
}

pub struct SearchSettings {
    pub shared_context: Option<String>,
    related_overrides: BTreeMap<String, Vec<String>>,
}

impl SearchSettings {
    pub fn load(conn: &Connection, catalog: &Catalog, project_id: Option<&str>) -> Result<Self> {
        let mut settings = Self {
            shared_context: catalog.shared_context.clone(),
            related_overrides: BTreeMap::new(),
        };
        if schema_version(conn)? < PROJECT_SEARCH_SCHEMA_VERSION {
            return Ok(settings);
        }
        if let Some(override_id) = conn
            .query_row(
                "SELECT project_id FROM shared_search_settings WHERE singleton=1",
                [],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
        {
            settings.shared_context = match override_id {
                Some(id) if available(conn, catalog, &id)? => Some(id),
                _ => None,
            };
        }
        let mut statement = if project_id.is_some() {
            conn.prepare("SELECT project_id, related_projects FROM project_search_settings WHERE project_id=?1")?
        } else {
            conn.prepare("SELECT project_id, related_projects FROM project_search_settings")?
        };
        let rows = statement.query_map(params_from_iter(project_id), |row| {
            Ok((row.get(0)?, stored_json(row, 1)?))
        })?;
        for row in rows {
            let (id, related) = row?;
            settings.related_overrides.insert(id, related);
        }
        Ok(settings)
    }

    pub fn related_for<'a>(&'a self, project: &'a Project) -> &'a [String] {
        self.related_overrides
            .get(&project.id)
            .unwrap_or(&project.related_projects)
    }
}

pub fn search_scope(
    conn: &Connection,
    catalog: &Catalog,
    project: &Project,
) -> Result<ProjectSearchScope> {
    let settings = SearchSettings::load(conn, catalog, Some(&project.id))?;
    let mut related_projects = Vec::new();
    for id in settings.related_for(project) {
        if available(conn, catalog, id)? {
            related_projects.push(id.clone());
        }
    }
    Ok(ProjectSearchScope {
        project_id: project.id.clone(),
        shared_context: settings.shared_context,
        related_projects,
    })
}

pub fn configure_search(
    conn: &mut Connection,
    catalog: &Catalog,
    mut input: ConfigureProjectSearch,
) -> Result<ProjectSearchScope> {
    if input.clear_shared_context && input.shared_context.is_some() {
        return Err(Error::invalid(
            "Choose either shared_context or clear_shared_context.",
        ));
    }
    if !input.clear_shared_context
        && input.shared_context.is_none()
        && input.related_projects.is_none()
    {
        return Err(Error::invalid("Provide a search setting to update."));
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let project = resolve(&tx, catalog, &input.project_id)?;
    if let Some(related) = &mut input.related_projects {
        if related.len() > MAX_RELATED_PROJECTS {
            return Err(Error::invalid(format!(
                "A project can have at most {MAX_RELATED_PROJECTS} related projects."
            )));
        }
        related.sort_unstable();
        if related.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(Error::invalid("Duplicate related project ID."));
        }
        for id in related.iter() {
            if id == &project.id {
                return Err(Error::invalid("A project cannot relate to itself."));
            }
            valid_id(id).map_err(|error| Error::invalid(error.message))?;
            resolve(&tx, catalog, id)?;
        }
        let json = serde_json::to_string(related).map_err(|_| serialization_error())?;
        tx.execute(
            "INSERT INTO project_search_settings (project_id, related_projects) VALUES (?1, ?2)
             ON CONFLICT(project_id) DO UPDATE SET related_projects=excluded.related_projects",
            params![project.id, json],
        )?;
    }
    if let Some(id) = &input.shared_context {
        valid_id(id).map_err(|error| Error::invalid(error.message))?;
        resolve(&tx, catalog, id)?;
    }
    if input.clear_shared_context || input.shared_context.is_some() {
        // A null value in this row explicitly overrides a legacy shared context.
        tx.execute(
            "INSERT INTO shared_search_settings (singleton, project_id) VALUES (1, ?1)
             ON CONFLICT(singleton) DO UPDATE SET project_id=excluded.project_id",
            [&input.shared_context],
        )?;
    }
    let scope = search_scope(&tx, catalog, &project)?;
    tx.commit()?;
    Ok(scope)
}

fn available(conn: &Connection, catalog: &Catalog, id: &str) -> Result<bool> {
    Ok(catalog.projects.contains_key(id) || stored_description(conn, id)?.is_some())
}

pub fn resolve<'a>(conn: &Connection, catalog: &'a Catalog, id: &str) -> Result<Cow<'a, Project>> {
    match catalog.project(id) {
        Ok(project) => Ok(Cow::Borrowed(project)),
        Err(missing) => match stored_description(conn, id)? {
            Some(description) => Ok(Cow::Owned(Project::managed(id.to_owned(), description)?)),
            None => Err(missing),
        },
    }
}

pub fn resolve_existing<'a>(catalog: &'a Catalog, id: &str) -> Result<Cow<'a, Project>> {
    match catalog.project(id) {
        Ok(project) => Ok(Cow::Borrowed(project)),
        Err(missing) => match Storage::read_if_present(&catalog.storage)? {
            Some(conn) => resolve(&conn, catalog, id),
            None => Err(missing),
        },
    }
}

pub fn list<'a>(conn: &Connection, catalog: &'a Catalog) -> Result<Vec<Cow<'a, Project>>> {
    let mut projects: Vec<_> = catalog.projects.values().map(Cow::Borrowed).collect();
    if schema_version(conn)? == LEGACY_SCHEMA_VERSION {
        return Ok(projects);
    }

    for (id, description) in stored_projects(conn)? {
        // A configured project takes precedence so approved sources can be attached
        // to an existing project ID without moving its notes.
        if !catalog.projects.contains_key(&id) {
            projects.push(Cow::Owned(Project::managed(id, description)?));
        }
    }
    if projects.len() > MAX_PROJECTS {
        return Err(project_limit());
    }
    projects.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    Ok(projects)
}

pub fn create(
    conn: &mut Connection,
    catalog: &Catalog,
    id: &str,
    description: &str,
) -> Result<ProjectCreated> {
    valid_id(id).map_err(|error| Error::invalid(error.message))?;
    check_text(description, 384, "project description")?;
    if catalog.projects.contains_key(id) {
        return Err(Error::new(
            "PROJECT_EXISTS",
            "This project ID is already configured. Use the existing project.",
        ));
    }

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut created = false;
    if let Some(existing) = stored_description(&tx, id)? {
        if existing != description {
            return Err(Error::new(
                "PROJECT_EXISTS",
                "This project ID already uses a different description.",
            ));
        }
    } else {
        // A removed TOML can still own stored content. Only restoring its
        // configuration should make the old project visible again.
        let reserved: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM entries WHERE project_id = ?1
               UNION ALL SELECT 1 FROM index_state WHERE project_id = ?1
               UNION ALL SELECT 1 FROM managed_rules WHERE project_id = ?1
               UNION ALL SELECT 1 FROM tickets WHERE project_id = ?1)",
            [id],
            |row| row.get(0),
        )?;
        if reserved {
            return Err(Error::new(
                "PROJECT_EXISTS",
                "This project ID owns stored content. Restore its catalog configuration.",
            ));
        }

        let managed = stored_projects(&tx)?;
        let distinct = managed
            .iter()
            .filter(|(id, _)| !catalog.projects.contains_key(id))
            .count()
            + catalog.projects.len();
        if distinct >= MAX_PROJECTS {
            return Err(project_limit());
        }
        tx.execute(
            "INSERT INTO managed_projects (project_id, description) VALUES (?1, ?2)",
            params![id, description],
        )?;
        created = true;
    }
    tx.commit()?;
    Ok(ProjectCreated {
        project_id: id.to_owned(),
        description: description.to_owned(),
        created,
    })
}

fn stored_description(conn: &Connection, id: &str) -> Result<Option<String>> {
    if schema_version(conn)? == LEGACY_SCHEMA_VERSION {
        return Ok(None);
    }
    Ok(conn
        .query_row(
            "SELECT description FROM managed_projects WHERE project_id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?)
}

fn stored_projects(conn: &Connection) -> Result<Vec<(String, String)>> {
    let mut statement = conn.prepare("SELECT project_id, description FROM managed_projects")?;
    Ok(statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

fn project_limit() -> Error {
    Error::new(
        "PROJECT_LIMIT",
        format!("The catalog may contain at most {MAX_PROJECTS} projects."),
    )
}
