use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use crate::{
    projects::{ConfigureProjectSearch, ProjectCreated, ProjectSearchScope},
    rules::{SaveRule, StoredRule},
    tickets::{SaveTicket, Ticket, TicketStatus},
};

#[derive(Default, Deserialize, JsonSchema)]
pub struct Pagination {
    /// Maximum items on this page, from 1 to 50. Default 12.
    #[schemars(range(min = 1, max = 50))]
    pub limit: Option<usize>,
    /// Opaque continuation returned by the previous page of this same query.
    pub cursor: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct SearchRequest {
    /// Exact ID from list_projects.
    pub project_id: String,
    /// Text, keyword, path, or error to find. Omit to list recent saved entries.
    pub query: Option<String>,
    /// Only return saved entries of this kind, for example note.
    pub kind: Option<EventKind>,
    /// Optional exact material version. Includes unversioned results only when omitted.
    pub version: Option<String>,
    /// all (default): this project, shared context and directly related projects.
    #[serde(default)]
    pub scope: SearchScope,
    #[serde(flatten)]
    pub page: Pagination,
}

#[derive(JsonSchema)]
#[schemars(untagged, extend("type" = "object"))]
pub enum SearchContextRequest {
    Action(SearchAction),
    Context(SearchRequest),
}

impl<'de> Deserialize<'de> for SearchContextRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        if value.get("action").is_some() {
            serde_json::from_value(value)
                .map(Self::Action)
                .map_err(D::Error::custom)
        } else {
            serde_json::from_value(value)
                .map(Self::Context)
                .map_err(D::Error::custom)
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum SearchAction {
    ListRules {
        /// Omit to list global and public rules. Specify a project to include its own rules.
        project_id: Option<String>,
        rule_id: Option<String>,
        #[serde(flatten)]
        page: Pagination,
    },
    ListTickets {
        project_id: String,
        ticket_id: Option<String>,
        status: Option<TicketStatus>,
        #[serde(flatten)]
        page: Pagination,
    },
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SearchScope {
    #[default]
    All,
    Project,
    Shared,
    Related,
}

#[derive(Deserialize, JsonSchema)]
pub struct OpenRequest {
    /// The project_id returned alongside the reference.
    pub project_id: String,
    /// A reference returned by search_context, record_context or open_reference.
    pub reference_id: String,
    /// Set to false to read a page or entry without the other revisions. Default true.
    pub include_timeline: Option<bool>,
    #[serde(flatten)]
    pub page: Pagination,
}

#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
#[schemars(extend("type" = "object"))]
pub enum RecordContextRequest {
    Action(RecordAction),
    Entry(Box<RecordRequest>),
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecordAction {
    CreateProject {
        /// Stable ID for the new project.
        project_id: String,
        /// Short description of the project and what its wiki covers.
        description: String,
    },
    ConfigureProjectSearch(ConfigureProjectSearch),
    SaveRule(SaveRule),
    SaveTicket(SaveTicket),
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordRequest {
    /// Exact ID from list_projects.
    pub project_id: String,
    /// Unique per project and logical operation. Reuse with identical content to retry.
    pub idempotency_key: String,
    /// Existing investigation ID. Omit to start a new investigation.
    pub investigation_id: Option<String>,
    /// ID of the earlier entry this observation revisits, in the same investigation.
    pub supersedes: Option<String>,
    /// Defaults to note for ordinary annotations.
    #[serde(default)]
    pub kind: EventKind,
    /// A short note title, finding, or decision.
    pub summary: String,
    pub question: Option<String>,
    pub answer: Option<String>,
    /// Search terms such as identifiers, filenames and error text (at most 8).
    #[serde(default)]
    pub keywords: Vec<String>,
    /// Version of the material investigated, when known.
    pub version: Option<String>,
    /// What the referenced verification demonstrated. Required for verified_fix.
    pub verification: Option<String>,
    /// Up to four authorized excerpts. Label cause and verification separately.
    #[serde(default)]
    pub evidence: Vec<EvidenceInput>,
    /// Optional page text, up to 64 KiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

#[derive(Clone, Copy, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    #[default]
    Note,
    Symptom,
    Hypothesis,
    Attempt,
    Observation,
    Diagnosis,
    Decision,
    VerifiedFix,
    Correction,
    Contradiction,
}

impl EventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Symptom => "symptom",
            Self::Hypothesis => "hypothesis",
            Self::Attempt => "attempt",
            Self::Observation => "observation",
            Self::Diagnosis => "diagnosis",
            Self::Decision => "decision",
            Self::VerifiedFix => "verified_fix",
            Self::Correction => "correction",
            Self::Contradiction => "contradiction",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Context,
    Cause,
    Verification,
}

impl Purpose {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Context => "context",
            Self::Cause => "cause",
            Self::Verification => "verification",
        }
    }
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, tag = "type", rename_all = "snake_case")]
pub enum EvidenceInput {
    File {
        purpose: Purpose,
        /// Named source from list_projects.
        source_id: String,
        /// Relative path in the named source.
        path: String,
        /// First line, inclusive and 1-based.
        start_line: u32,
        /// Last line, inclusive. Omit to read only start_line.
        end_line: Option<u32>,
        /// Execution ID for log evidence, when known.
        run_id: Option<String>,
    },
    Pasted {
        purpose: Purpose,
        /// Origin label such as a test command or tool, without credentials.
        origin: String,
        /// Explicitly authorized plain-text output.
        text: String,
        version: Option<String>,
        run_id: Option<String>,
    },
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
pub struct EventDetail {
    pub kind: EventKind,
    pub supersedes: Option<String>,
    pub summary: String,
    pub question: Option<String>,
    pub answer: Option<String>,
    pub keywords: Vec<String>,
    pub version: Option<String>,
    pub verification: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Origin {
    File {
        source_id: String,
        path: String,
        start_line: u32,
        end_line: u32,
        version: Option<String>,
        run_id: Option<String>,
    },
    Pasted {
        origin: String,
        version: Option<String>,
        run_id: Option<String>,
    },
}

#[derive(Serialize, JsonSchema)]
pub struct RecordOutput {
    pub project_id: String,
    pub investigation_id: String,
    pub entry_id: String,
    pub reference_id: String,
    /// Stable reference to the newest revision of a note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_reference_id: Option<String>,
    pub sequence: i64,
    pub recorded_at: String,
    pub replayed: bool,
    pub evidence: Vec<EvidenceLink>,
}

#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
#[schemars(extend("type" = "object"))]
pub enum RecordContextOutput {
    Project(ProjectCreated),
    ProjectSearch(ProjectSearchScope),
    Entry(RecordOutput),
    Rule(StoredRule),
    Ticket(Ticket),
}

#[derive(Serialize, JsonSchema)]
pub struct EvidenceLink {
    pub reference_id: String,
    pub purpose: Purpose,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CurrentStatus {
    Matches,
    Changed,
    Missing,
    Unavailable,
    NotApplicable,
}

#[derive(Serialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OpenItem {
    Entry {
        entry_id: String,
        sequence: i64,
        recorded_at: String,
        #[serde(flatten)]
        detail: EventDetail,
        evidence: Vec<EvidenceLink>,
    },
    NoteText {
        text: String,
    },
    Evidence {
        reference_id: String,
        purpose: Purpose,
        sha256: String,
        origin: Origin,
        excerpt: String,
        current_status: CurrentStatus,
    },
    TimelineEntry {
        reference_id: String,
        sequence: i64,
        recorded_at: String,
        kind: EventKind,
        summary: String,
        version: Option<String>,
        verified: bool,
    },
    IndexedFile {
        reference_id: String,
        sha256: String,
        origin: Origin,
        excerpt: String,
        current_status: CurrentStatus,
    },
}

#[derive(Serialize, JsonSchema)]
pub struct OpenMeta {
    pub project_id: String,
    pub reference_id: String,
    pub investigation_id: Option<String>,
}

#[derive(Serialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SearchHit {
    Entry {
        project_id: String,
        reference_id: String,
        investigation_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        page_reference_id: Option<String>,
        kind: EventKind,
        summary: String,
        /// Plain-text excerpt for a matching wiki page.
        #[serde(skip_serializing_if = "Option::is_none")]
        preview: Option<String>,
        version: Option<String>,
        verification: Option<String>,
        recorded_at: String,
        evidence: Vec<EvidenceLink>,
    },
    IndexedFile {
        project_id: String,
        reference_id: String,
        source_id: String,
        path: String,
        version: Option<String>,
        start_line: u32,
        end_line: u32,
        preview: String,
    },
}

#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IndexState {
    NotSearched,
    NotIndexed,
    Stale,
    Empty,
    Ready,
    Unavailable,
}

#[derive(Clone, Serialize, JsonSchema)]
pub struct ProjectIndex {
    pub project_id: String,
    pub index_state: IndexState,
    pub index_reason: Option<&'static str>,
    pub indexed_at: Option<String>,
    pub indexed_files: u32,
    pub indexed_chunks: u32,
    pub skipped_files: u32,
}

#[derive(Serialize, JsonSchema)]
pub struct SearchMeta {
    #[serde(flatten)]
    pub origin: ProjectIndex,
    pub scope: SearchScope,
    pub searched_projects: Vec<ProjectIndex>,
}
