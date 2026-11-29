use serde::{Deserialize, Serialize};

use crate::{
    config::{Catalog, Project, valid_id},
    error::{Error, Result},
    policy::check_text,
};

pub const MAX_RULE_BYTES: usize = 8_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleDefinition {
    id: String,
    text: String,
    version: String,
    #[serde(default)]
    public: bool,
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleScope {
    Global,
    Public,
    Project,
}

impl RuleScope {
    fn label(self) -> &'static str {
        match self {
            Self::Global => "geral",
            Self::Public => "pública no catálogo",
            Self::Project => "do projeto",
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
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
                check_text(&rule.text, 600, "business rule text")?;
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

pub fn effective(catalog: &Catalog, project: Option<&Project>) -> Vec<Rule> {
    catalog
        .global_rules
        .iter()
        .chain(
            catalog
                .projects
                .values()
                .flat_map(|source| &source.business_rules)
                .filter(|rule| rule.scope == RuleScope::Public),
        )
        .chain(
            project
                .into_iter()
                .flat_map(|project| &project.business_rules)
                .filter(|rule| rule.scope == RuleScope::Project),
        )
        .cloned()
        .collect()
}
