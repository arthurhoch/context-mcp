use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
};

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    error::{Error, Result},
    policy::{check_text, digest},
    rules::{Rule, RuleDefinition, RuleScope},
};

pub(crate) const MAX_PROJECTS: usize = 256;
pub(crate) const MAX_RELATED_PROJECTS: usize = 12;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Global {
    config_version: u32,
    projects_dir: Option<PathBuf>,
    storage_dir: PathBuf,
    shared_context: Option<String>,
    #[serde(default)]
    business_rules: Vec<RuleDefinition>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectFile {
    id: String,
    description: String,
    #[serde(default)]
    related_projects: Vec<String>,
    #[serde(default)]
    sources: Vec<SourceFile>,
    #[serde(default)]
    business_rules: Vec<RuleDefinition>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SourceFile {
    id: String,
    root: PathBuf,
    kind: SourceKind,
    version: Option<String>,
    include: Vec<String>,
    #[serde(default)]
    exclude: Vec<String>,
}

#[derive(Clone, Copy, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Code,
    Docs,
    Logs,
}

pub struct Catalog {
    pub storage: PathBuf,
    pub projects: BTreeMap<String, Project>,
    pub shared_context: Option<String>,
    pub global_rules: Vec<Rule>,
}

#[derive(Clone)]
pub struct Project {
    pub id: String,
    pub description: String,
    pub related_projects: Vec<String>,
    pub sources: BTreeMap<String, Source>,
    pub fingerprint: String,
    pub business_rules: Vec<Rule>,
}

#[derive(Clone)]
pub struct Source {
    pub id: String,
    pub root: PathBuf,
    pub kind: SourceKind,
    pub version: Option<String>,
    pub include: GlobSet,
    pub exclude: GlobSet,
}

impl Catalog {
    pub fn load(file: &Path) -> Result<Self> {
        let file =
            fs::canonicalize(file).map_err(|_| config_error("Cannot locate the global TOML."))?;
        let global: Global = read_toml(&file)?;
        if global.config_version != 1 {
            return Err(config_error("config_version must be 1."));
        }
        let storage = relative_to(&file, &global.storage_dir, false)?;
        for name in ["Cargo.toml", ".git"] {
            if storage.ancestors().any(|parent| parent.join(name).exists()) {
                return Err(config_error("Keep storage outside code repositories."));
            }
        }

        let mut projects = BTreeMap::new();
        if let Some(projects_dir) = global.projects_dir {
            let projects_dir = relative_to(&file, &projects_dir, false)?;
            if projects_dir.starts_with(&storage) || storage.starts_with(&projects_dir) {
                return Err(config_error(
                    "The catalog and storage directories must be separate.",
                ));
            }
            let entries = fs::read_dir(projects_dir)
                .map_err(|_| config_error("Cannot read projects_dir."))?;
            for entry in entries {
                let entry = entry?;
                if entry.path().extension().is_none_or(|ext| ext != "toml")
                    || !entry.file_type()?.is_file()
                {
                    continue;
                }
                let project = Project::load(&entry.path(), &storage)?;
                if projects.contains_key(&project.id) {
                    return Err(config_error("Duplicate project ID."));
                }
                if projects.len() == MAX_PROJECTS {
                    return Err(config_error(format!(
                        "The catalog may contain at most {MAX_PROJECTS} projects."
                    )));
                }
                projects.insert(project.id.clone(), project);
            }
        }
        if let Some(id) = &global.shared_context {
            valid_id(id)?;
            if !projects.contains_key(id) {
                return Err(config_error(format!(
                    "Unknown shared_context project: {id}."
                )));
            }
        }
        for project in projects.values() {
            for related in &project.related_projects {
                if !projects.contains_key(related) {
                    return Err(config_error(format!(
                        "Unknown related project {related} in {}.",
                        project.id
                    )));
                }
            }
        }
        let global_rules = Rule::load(global.business_rules, None)?;
        let mut rule_ids = std::collections::BTreeSet::new();
        for rule in global_rules.iter().chain(
            projects
                .values()
                .flat_map(|project| &project.business_rules),
        ) {
            if !rule_ids.insert(&rule.id) {
                return Err(config_error(format!(
                    "Duplicate business rule ID: {}.",
                    rule.id
                )));
            }
        }
        let shared_rule_bytes: usize = global_rules
            .iter()
            .chain(
                projects
                    .values()
                    .flat_map(|project| &project.business_rules)
                    .filter(|rule| rule.scope == RuleScope::Public),
            )
            .map(Rule::context_bytes)
            .sum();
        if shared_rule_bytes > crate::rules::MAX_RULE_BYTES
            || projects.values().any(|project| {
                shared_rule_bytes
                    + project
                        .business_rules
                        .iter()
                        .filter(|rule| rule.scope == RuleScope::Project)
                        .map(Rule::context_bytes)
                        .sum::<usize>()
                    > crate::rules::MAX_RULE_BYTES
            })
        {
            return Err(config_error(
                "Business rules exceed the context budget for a project. Keep automatically supplied rules concise.",
            ));
        }
        Ok(Self {
            storage,
            projects,
            shared_context: global.shared_context,
            global_rules,
        })
    }

    pub fn project(&self, id: &str) -> Result<&Project> {
        self.projects.get(id).ok_or_else(|| {
            Error::new(
                "PROJECT_NOT_FOUND",
                "Use an exact project_id from list_projects.",
            )
        })
    }
}

impl Project {
    pub(crate) fn managed(id: String, description: String) -> Result<Self> {
        Ok(Self {
            id,
            description,
            related_projects: Vec::new(),
            sources: BTreeMap::new(),
            fingerprint: sources_fingerprint(&[])?,
            business_rules: Vec::new(),
        })
    }

    fn load(file: &Path, storage: &Path) -> Result<Self> {
        let mut project: ProjectFile = read_toml(file)?;
        valid_id(&project.id)?;
        check_text(&project.description, 384, "project description")?;
        if project.related_projects.len() > MAX_RELATED_PROJECTS {
            return Err(config_error(format!(
                "A project can have at most {MAX_RELATED_PROJECTS} related projects."
            )));
        }
        project.related_projects.sort_unstable();
        for id in &project.related_projects {
            valid_id(id)?;
            if id == &project.id {
                return Err(config_error("A project cannot relate to itself."));
            }
        }
        if project
            .related_projects
            .windows(2)
            .any(|ids| ids[0] == ids[1])
        {
            return Err(config_error("Duplicate related project ID."));
        }
        if project.sources.len() > 12 {
            return Err(config_error("A project can have at most 12 sources."));
        }

        project
            .sources
            .sort_by(|left, right| left.id.cmp(&right.id));
        let mut sources = BTreeMap::new();
        for definition in &mut project.sources {
            valid_id(&definition.id)?;
            if let Some(version) = &definition.version {
                check_text(version, 100, "source version")?;
            }
            definition.root = relative_to(file, &definition.root, true)?;
            if definition.root.parent().is_none() {
                return Err(config_error(
                    "Configure a specific directory instead of a volume root.",
                ));
            }
            if storage.starts_with(&definition.root) || definition.root.starts_with(storage) {
                return Err(config_error("Storage must be outside every source root."));
            }
            if definition.include.is_empty() {
                return Err(config_error("Each source needs at least one include glob."));
            }
            let source = Source {
                id: definition.id.clone(),
                root: definition.root.clone(),
                kind: definition.kind,
                version: definition.version.clone(),
                include: globs(&definition.include)?,
                exclude: globs(&definition.exclude)?,
            };
            if sources.insert(source.id.clone(), source).is_some() {
                return Err(config_error("Duplicate source ID in project."));
            }
        }
        let business_rules = Rule::load(project.business_rules, Some(&project.id))?;
        Ok(Self {
            id: project.id,
            description: project.description,
            related_projects: project.related_projects,
            sources,
            fingerprint: sources_fingerprint(&project.sources)?,
            business_rules,
        })
    }
}

fn sources_fingerprint(sources: &[SourceFile]) -> Result<String> {
    // Bump the marker when build-time filtering or index content changes.
    let mut definition = b"context-index-v2\0".to_vec();
    definition.extend(
        serde_json::to_vec(sources).map_err(|_| config_error("Cannot encode source paths."))?,
    );
    Ok(digest(&definition))
}

fn relative_to(file: &Path, value: &Path, allow_unavailable: bool) -> Result<PathBuf> {
    if value.as_os_str().is_empty() {
        return Err(config_error("Catalog paths cannot be empty."));
    }
    #[cfg(not(windows))]
    if value.to_string_lossy().contains('\\')
        || value.to_string_lossy().as_bytes().get(1) == Some(&b':')
    {
        return Err(config_error(
            "Windows paths require running the catalog on Windows.",
        ));
    }
    #[cfg(windows)]
    if !value.is_absolute()
        && (value.has_root() || matches!(value.components().next(), Some(Component::Prefix(_))))
    {
        return Err(config_error(
            "Use a full Windows path or a path relative to the TOML.",
        ));
    }
    let parent = file
        .parent()
        .ok_or_else(|| config_error("TOML path has no parent directory."))?;
    let path = parent.join(value);
    match resolve_existing_prefix(&path) {
        Ok(path) => Ok(path),
        Err(_) if allow_unavailable => {
            // An offline source must not prevent opening historical memory.
            let mut absolute = PathBuf::new();
            for component in path.components() {
                match component {
                    Component::ParentDir => {
                        absolute.pop();
                    }
                    Component::CurDir => {}
                    part => absolute.push(part.as_os_str()),
                }
            }
            Ok(absolute)
        }
        Err(_) => Err(config_error("Cannot resolve a catalog path.")),
    }
}

fn resolve_existing_prefix(path: &Path) -> io::Result<PathBuf> {
    match fs::canonicalize(path) {
        Ok(path) => Ok(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let Some(parent) = path.parent() else {
                return Err(error);
            };
            if path.ends_with("..") {
                let mut resolved = resolve_existing_prefix(parent)?;
                resolved.pop();
                return Ok(resolved);
            }
            let name = path.file_name().ok_or(error)?;
            Ok(resolve_existing_prefix(parent)?.join(name))
        }
        Err(error) => Err(error),
    }
}

pub fn read_toml<T: DeserializeOwned>(file: &Path) -> Result<T> {
    let filename = file.file_name().unwrap_or_default().to_string_lossy();
    let mut bytes = Vec::new();
    fs::File::open(file)?.take(65_537).read_to_end(&mut bytes)?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| config_error(format!("{filename} must be UTF-8.")))?;
    if bytes.len() > 65_536 {
        return Err(config_error(format!("{filename} exceeds 64 KiB.")));
    }
    toml::from_str(text).map_err(|error| {
        let line = error.span().map_or(1, |span| {
            bytes[..span.start]
                .iter()
                .filter(|&&byte| byte == b'\n')
                .count()
                + 1
        });
        config_error(format!(
            "Invalid TOML or fields in {filename}, near line {line}."
        ))
    })
}

pub fn valid_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 48
        || !id.as_bytes()[0].is_ascii_alphanumeric()
        || !id.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
        })
    {
        return Err(config_error(
            "IDs must start with a lowercase letter or digit and use up to 48 ASCII letters, digits, hyphens or underscores.",
        ));
    }
    Ok(())
}

fn globs(patterns: &[String]) -> Result<GlobSet> {
    let mut globs = GlobSetBuilder::new();
    if patterns.len() > 64 {
        return Err(config_error("A filter list can contain at most 64 globs."));
    }
    for pattern in patterns {
        if pattern.is_empty() || pattern.len() > 200 || pattern.contains('\\') {
            return Err(config_error(
                "Use nonempty globs with forward slashes and at most 200 bytes.",
            ));
        }
        let glob = GlobBuilder::new(pattern)
            .case_insensitive(true)
            .literal_separator(true)
            .build()
            .map_err(|_| config_error("Invalid source glob."))?;
        globs.add(glob);
    }
    globs
        .build()
        .map_err(|_| config_error("Cannot compile source filters."))
}

fn config_error(message: impl Into<String>) -> Error {
    Error::new("CONFIG_INVALID", message)
}
