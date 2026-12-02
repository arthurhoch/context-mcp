use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    config::{Catalog, Project, valid_id},
    error::{Error, Result},
    policy::check_text,
    projects,
    storage::{MANAGED_KNOWLEDGE_SCHEMA_VERSION, Storage, schema_version},
};

pub const MAX_RULE_BYTES: usize = 8_000;
const MAX_TEXT_BYTES: usize = 600;

pub(crate) const SCHEMA: &str = "CREATE TABLE managed_rules (
    id TEXT PRIMARY KEY,
    project_id TEXT,
    scope TEXT NOT NULL CHECK(scope IN ('global', 'public', 'project')),
    text TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK(revision > 0),
    CHECK((scope = 'global') = (project_id IS NULL))
) STRICT;";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleDefinition {
    id: String,
    text: String,
    version: String,
    #[serde(default)]
    public: bool,
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RuleScope {
    Global,
    Public,
    Project,
}

impl RuleScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Public => "public",
            Self::Project => "project",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Global => "geral",
            Self::Public => "pública no catálogo",
            Self::Project => "do projeto",
        }
    }
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
pub struct Rule {
    pub id: String,
    pub scope: RuleScope,
    pub project_id: Option<String>,
    pub version: String,
    pub text: String,
}

impl Rule {
    pub fn load(definitions: Vec<RuleDefinition>, project_id: Option<&str>) -> Result<Vec<Self>> {
        definitions
            .into_iter()
            .map(|rule| {
                valid_id(&rule.id)?;
                check_text(&rule.text, MAX_TEXT_BYTES, "business rule text")?;
                check_text(&rule.version, 64, "business rule version")?;
                if rule.version.contains(['\r', '\n', '\t']) {
                    return Err(Error::invalid(
                        "A business rule version must fit on one line.",
                    ));
                }
                let scope = match (project_id, rule.public) {
                    (None, false) => RuleScope::Global,
                    (Some(_), false) => RuleScope::Project,
                    (Some(_), true) => RuleScope::Public,
                    (None, true) => {
                        return Err(Error::invalid(
                            "Global business rules already apply everywhere.",
                        ));
                    }
                };
                Ok(Self {
                    id: rule.id,
                    scope,
                    project_id: project_id.map(str::to_owned),
                    version: rule.version,
                    text: rule.text,
                })
            })
            .collect()
    }

    pub fn context_bytes(&self) -> usize {
        self.id.len()
            + self.version.len()
            + self.text.len()
            + self.project_id.as_ref().map_or(0, String::len)
            + 120
    }

    pub fn render(&self) -> String {
        let owner = self.project_id.as_deref().unwrap_or("catálogo");
        format!(
            "- {} | v{} | {} | {}\n  {}\n",
            self.id,
            self.version,
            self.scope.label(),
            owner,
            self.text.replace('\n', "\n  ")
        )
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveRule {
    /// Catalog-wide stable rule ID.
    pub rule_id: String,
    /// Omit for global rules. Required for project and public rules.
    pub project_id: Option<String>,
    pub scope: RuleScope,
    pub text: String,
    /// Omit when creating a rule. Use the current revision when editing it.
    pub expected_revision: Option<i64>,
}

#[derive(Serialize, JsonSchema)]
pub struct StoredRule {
    pub rule: Rule,
    /// Null for rules owned by the operator's TOML configuration.
    pub revision: Option<i64>,
}

pub fn save(conn: &mut Connection, catalog: &Catalog, input: SaveRule) -> Result<StoredRule> {
    valid_id(&input.rule_id).map_err(|error| Error::invalid(error.message))?;
    check_text(&input.text, MAX_TEXT_BYTES, "business rule text")?;
    if (input.scope == RuleScope::Global) != input.project_id.is_none() {
        return Err(Error::invalid(
            "Use project_id for project and public rules. Omit it for global rules.",
        ));
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(id) = &input.project_id {
        projects::resolve(&tx, catalog, id)?;
    }
    if configured(catalog).any(|rule| rule.id == input.rule_id) {
        return Err(Error::new(
            "RULE_CONFIGURED",
            "This rule is managed by the catalog operator.",
        ));
    }
    let current = tx
        .query_row(
            "SELECT id, project_id, scope, text, revision FROM managed_rules WHERE id=?1",
            [&input.rule_id],
            read_rule,
        )
        .optional()?;
    let current_revision = current.as_ref().and_then(|item| item.revision);
    if let Some(current) = current
        && current.rule.project_id == input.project_id
        && current.rule.scope == input.scope
        && current.rule.text == input.text
    {
        return Ok(current);
    }
    if current_revision != input.expected_revision {
        return Err(Error::new(
            "RULE_CHANGED",
            "Read the current rule and reconcile its revision before saving.",
        ));
    }

    let revision = current_revision
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| {
            Error::new(
                "STORAGE_ERROR",
                "The rule revision exceeded the storage limit.",
            )
        })?;
    let rule = Rule {
        id: input.rule_id,
        project_id: input.project_id,
        scope: input.scope,
        version: revision.to_string(),
        text: input.text,
    };
    tx.execute(
        "INSERT INTO managed_rules (id, project_id, scope, text, revision) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET project_id=excluded.project_id, scope=excluded.scope,
         text=excluded.text, revision=excluded.revision",
        params![rule.id, rule.project_id, rule.scope.as_str(), rule.text, revision],
    )?;
    validate_budget(&tx, catalog)?;
    tx.commit()?;
    Ok(StoredRule {
        rule,
        revision: Some(revision),
    })
}

pub fn list(
    conn: &Connection,
    catalog: &Catalog,
    project_id: Option<&str>,
) -> Result<Vec<StoredRule>> {
    let project = project_id
        .map(|id| projects::resolve(conn, catalog, id))
        .transpose()?;
    let mut rules = configured_for(catalog, project.as_deref());
    if schema_version(conn)? >= MANAGED_KNOWLEDGE_SCHEMA_VERSION {
        let mut statement = conn.prepare(
            "SELECT id, project_id, scope, text, revision FROM managed_rules
             WHERE scope<>'project' OR project_id=?1",
        )?;
        let configured_ids: BTreeSet<_> =
            configured(catalog).map(|rule| rule.id.as_str()).collect();
        for item in statement.query_map([project_id], read_rule)? {
            let item = item?;
            if !configured_ids.contains(item.rule.id.as_str())
                && has_owner(conn, catalog, &item.rule)?
            {
                rules.push(item);
            }
        }
    }
    rules.sort_unstable_by(|left, right| left.rule.id.cmp(&right.rule.id));
    Ok(rules)
}

pub fn for_hook(catalog: &Catalog, project_id: Option<&str>) -> Result<Vec<Rule>> {
    let rules = match Storage::read_if_present(&catalog.storage)? {
        Some(mut conn) => {
            let view = conn.transaction()?;
            list(&view, catalog, project_id)?
        }
        None => configured_for(
            catalog,
            project_id.map(|id| catalog.project(id)).transpose()?,
        ),
    };
    if rules
        .iter()
        .map(|item| item.rule.context_bytes())
        .sum::<usize>()
        > MAX_RULE_BYTES
    {
        return Err(rule_limit());
    }
    Ok(rules.into_iter().map(|item| item.rule).collect())
}

fn configured(catalog: &Catalog) -> impl Iterator<Item = &Rule> {
    catalog.global_rules.iter().chain(
        catalog
            .projects
            .values()
            .flat_map(|project| &project.business_rules),
    )
}

fn configured_for(catalog: &Catalog, project: Option<&Project>) -> Vec<StoredRule> {
    configured(catalog)
        .filter(|rule| rule.scope != RuleScope::Project)
        .chain(
            project
                .into_iter()
                .flat_map(|project| &project.business_rules)
                .filter(|rule| rule.scope == RuleScope::Project),
        )
        .map(|rule| StoredRule {
            rule: rule.clone(),
            revision: None,
        })
        .collect()
}

fn read_rule(row: &Row<'_>) -> rusqlite::Result<StoredRule> {
    let revision: i64 = row.get(4)?;
    let scope = match row.get_ref(2)?.as_str()? {
        "global" => RuleScope::Global,
        "public" => RuleScope::Public,
        "project" => RuleScope::Project,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    Ok(StoredRule {
        rule: Rule {
            id: row.get(0)?,
            project_id: row.get(1)?,
            scope,
            text: row.get(3)?,
            version: revision.to_string(),
        },
        revision: Some(revision),
    })
}

fn has_owner(conn: &Connection, catalog: &Catalog, rule: &Rule) -> Result<bool> {
    let Some(id) = &rule.project_id else {
        return Ok(true);
    };
    match projects::resolve(conn, catalog, id) {
        Ok(_) => Ok(true),
        Err(error) if error.code == "PROJECT_NOT_FOUND" => Ok(false),
        Err(error) => Err(error),
    }
}

fn validate_budget(conn: &Connection, catalog: &Catalog) -> Result<()> {
    let projects = projects::list(conn, catalog)?;
    let project_ids: BTreeSet<_> = projects.iter().map(|project| project.id.as_str()).collect();
    let mut shared_bytes = 0;
    let mut project_bytes = BTreeMap::<String, usize>::new();
    let mut account = |rule: &Rule| {
        let bytes = rule.context_bytes();
        match (&rule.project_id, rule.scope) {
            (Some(id), RuleScope::Project) => {
                *project_bytes.entry(id.clone()).or_default() += bytes
            }
            _ => shared_bytes += bytes,
        }
    };
    let configured_ids: BTreeSet<_> = configured(catalog)
        .map(|rule| {
            account(rule);
            rule.id.as_str()
        })
        .collect();
    let mut statement =
        conn.prepare("SELECT id, project_id, scope, text, revision FROM managed_rules")?;
    for item in statement.query_map([], read_rule)? {
        let rule = item?.rule;
        if !configured_ids.contains(rule.id.as_str())
            && rule
                .project_id
                .as_deref()
                .is_none_or(|id| project_ids.contains(id))
        {
            account(&rule);
        }
    }
    if shared_bytes + project_bytes.values().max().copied().unwrap_or(0) > MAX_RULE_BYTES {
        return Err(rule_limit());
    }
    Ok(())
}

fn rule_limit() -> Error {
    Error::new(
        "RULE_LIMIT",
        "Effective business rules exceed 8,000 bytes. Shorten the rules before saving.",
    )
}
