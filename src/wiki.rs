use std::{borrow::Cow, collections::BTreeMap, sync::Arc};

use axum::{
    Router,
    extract::{Path, Query, State, rejection::QueryRejection},
    http::StatusCode,
    response::{Html, IntoResponse, Response},
    routing::get,
};
use rusqlite::{Connection, params};
use serde::Deserialize;
use tokio::sync::Semaphore;

use crate::{
    config::{Catalog, Project},
    error::Result,
    memory::{self, Entry, EntrySummary, stored_json},
    model::{EventKind, Pagination, SearchHit, SearchRequest, SearchScope},
    page::serialization_error,
    projects,
    rules::{self, RuleScope, StoredRule},
    search,
    storage::Storage,
    tickets::{self, TicketStatus},
};

const HISTORY_LIMIT: usize = 30;
const TICKET_PAGE_SIZE: i64 = 12;

struct Wiki {
    catalog: Arc<Catalog>,
    slots: Arc<Semaphore>,
}

type PageResponse = std::result::Result<Html<String>, PageError>;

struct PageError(StatusCode);

impl IntoResponse for PageError {
    fn into_response(self) -> Response {
        let title = match self.0 {
            StatusCode::NOT_FOUND => "Page or project not found",
            StatusCode::BAD_REQUEST => "Invalid wiki request",
            _ => "Wiki temporarily unavailable",
        };
        let content = format!("<h1>{title}</h1><p><a href=\"/wiki/\">Browse projects</a></p>");
        (self.0, Html(document(title, &content))).into_response()
    }
}

pub fn router(catalog: Arc<Catalog>) -> Router {
    Router::new()
        .route("/wiki/", get(home))
        .route("/wiki/-/rules", get(catalog_rules))
        .route("/wiki/{project}", get(space))
        .route("/wiki/{project}/rules", get(project_rules))
        .route("/wiki/{project}/tickets", get(project_tickets))
        .route("/wiki/{project}/ticket", get(ticket))
        .route("/wiki/{project}/{page}", get(page))
        .route("/wiki/{project}/revision/{entry}", get(revision))
        .with_state(Arc::new(Wiki {
            catalog,
            slots: Arc::new(Semaphore::new(4)),
        }))
}

impl Wiki {
    async fn read(
        self: Arc<Self>,
        render: impl FnOnce(&Connection, &Catalog) -> Result<String> + Send + 'static,
    ) -> PageResponse {
        let permit = self
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| PageError(StatusCode::SERVICE_UNAVAILABLE))?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let mut conn = Storage::read_existing(&self.catalog.storage)?;
            let view = conn.transaction()?;
            render(&view, &self.catalog)
        })
        .await
        .map_err(|_| PageError(StatusCode::SERVICE_UNAVAILABLE))?
        .map(Html)
        .map_err(|error| {
            PageError(match error.code {
                "REFERENCE_NOT_FOUND" | "PROJECT_NOT_FOUND" => StatusCode::NOT_FOUND,
                "CONTENT_FILTERED"
                | "INVALID_ARGUMENT"
                | "INVALID_CURSOR"
                | "SHARED_CONTEXT_NOT_CONFIGURED" => StatusCode::BAD_REQUEST,
                _ => StatusCode::SERVICE_UNAVAILABLE,
            })
        })
    }
}

async fn home(State(wiki): State<Arc<Wiki>>) -> PageResponse {
    wiki.read(render_home).await
}

fn render_home(conn: &Connection, catalog: &Catalog) -> Result<String> {
    let projects = projects::list(conn, catalog)?;
    let mut content =
        String::from("<h1>Projects</h1><p><a href=\"/wiki/-/rules\">Catalog rules</a></p>");
    if projects.is_empty() {
        content.push_str("<p>No projects yet. Create a project through your MCP client.</p>");
        return Ok(document("Projects", &content));
    }

    let ids = projects
        .iter()
        .map(|project| project.id.as_str())
        .collect::<Vec<_>>();
    let overviews = project_overviews(conn, &ids)?;
    content.push_str("<ul>");
    for project in projects {
        let id = escape(&project.id);
        content.push_str(&format!(
            "<li><h2><a href=\"/wiki/{id}\">{id}</a></h2><p>{}</p>",
            escape(&project.description)
        ));
        if let Some(overview) = overviews.get(&project.id) {
            let pages = if overview.page_count == 1 {
                "page"
            } else {
                "pages"
            };
            let investigation_id = escape(&overview.investigation_id);
            let recorded_at = escape(&overview.recorded_at);
            content.push_str(&format!(
                "<p>{} {pages} · Latest page <a href=\"/wiki/{id}/{investigation_id}\">{}</a> · <time datetime=\"{recorded_at}\">{recorded_at}</time></p>",
                overview.page_count,
                escape(&overview.summary),
            ));
        } else {
            content.push_str("<p>No pages yet.</p>");
        }
        content.push_str("</li>");
    }
    content.push_str("</ul>");
    Ok(document("Projects", &content))
}

async fn catalog_rules(State(wiki): State<Arc<Wiki>>) -> PageResponse {
    wiki.read(|conn, catalog| render_rules(conn, catalog, None))
        .await
}

async fn project_rules(
    State(wiki): State<Arc<Wiki>>,
    Path(project_id): Path<String>,
) -> PageResponse {
    wiki.read(move |conn, catalog| render_rules(conn, catalog, Some(&project_id)))
        .await
}

fn render_rules(conn: &Connection, catalog: &Catalog, project_id: Option<&str>) -> Result<String> {
    let rules = rules::list(conn, catalog, project_id)?;
    let title = if project_id.is_some() {
        "Project rules"
    } else {
        "Catalog rules"
    };
    let mut content = String::new();
    if let Some(project_id) = project_id {
        content.push_str(&project_link(project_id));
    }
    content.push_str(&format!("<h1>{title}</h1>"));
    if rules.is_empty() {
        content.push_str("<p>No rules yet.</p>");
    }
    for StoredRule { rule, revision } in rules {
        let scope = match rule.scope {
            RuleScope::Global => "General",
            RuleScope::Public => "Public",
            RuleScope::Project => "Project",
        };
        let version = match revision {
            Some(revision) => format!("Revision {revision}"),
            None => format!("Version {}", escape(&rule.version)),
        };
        let owner = rule.project_id.as_deref().map_or_else(String::new, |id| {
            let id = escape(id);
            format!(" · <a href=\"/wiki/{id}\">{id}</a>")
        });
        content.push_str(&format!(
            "<article><h2>{}</h2><p>{scope}{owner} · {version}</p><pre>\n{}</pre></article>",
            escape(&rule.id),
            escape(&rule.text)
        ));
    }
    Ok(document(title, &content))
}

struct ProjectOverview {
    page_count: i64,
    investigation_id: String,
    summary: String,
    recorded_at: String,
}

fn project_overviews(conn: &Connection, ids: &[&str]) -> Result<BTreeMap<String, ProjectOverview>> {
    let ids = serde_json::to_string(ids).map_err(|_| serialization_error())?;
    let mut statement = conn.prepare(
        "WITH overviews AS (
             SELECT e.project_id, count(DISTINCT e.investigation_id) AS page_count, max(e.seq) AS latest_seq
             FROM json_each(?1) p JOIN entries e ON e.project_id=p.value
             WHERE e.kind='note'
             GROUP BY e.project_id
         )
         SELECT o.project_id, o.page_count, e.investigation_id, e.detail, e.recorded_at
         FROM overviews o JOIN entries e ON e.seq=o.latest_seq",
    )?;
    let rows = statement.query_map([ids], |row| {
        let detail: EntrySummary = stored_json(row, 3)?;
        Ok((
            row.get(0)?,
            ProjectOverview {
                page_count: row.get(1)?,
                investigation_id: row.get(2)?,
                summary: detail.summary,
                recorded_at: row.get(4)?,
            },
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[derive(Deserialize)]
struct SearchForm {
    q: Option<String>,
    scope: Option<SearchScope>,
    cursor: Option<String>,
}

async fn space(
    State(wiki): State<Arc<Wiki>>,
    Path(project_id): Path<String>,
    form: std::result::Result<Query<SearchForm>, QueryRejection>,
) -> PageResponse {
    let Query(form) = form.map_err(|_| PageError(StatusCode::BAD_REQUEST))?;
    wiki.read(move |conn, catalog| {
        let project = projects::resolve(conn, catalog, &project_id)?;
        let query = form.q.as_deref().map(str::trim).unwrap_or_default();
        let scope = form.scope.unwrap_or(if query.is_empty() {
            SearchScope::Project
        } else {
            SearchScope::All
        });
        let search_page = |cursor| {
            search::search(
                conn,
                catalog,
                &project,
                SearchRequest {
                    project_id: project.id.clone(),
                    query: (!query.is_empty()).then(|| query.to_owned()),
                    kind: Some(EventKind::Note),
                    scope,
                    version: None,
                    page: Pagination { limit: None, cursor },
                },
            )
        };
        // A write can invalidate the continuation while the visitor reads a result.
        let (result, restarted) = match search_page(form.cursor) {
            Ok(result) => (result, false),
            Err(error) if error.code == "INVALID_CURSOR" => (search_page(None)?, true),
            Err(error) => return Err(error),
        };
        let project_id = &project.id;
        let query = escape(query);
        let checked = if matches!(form.scope, Some(SearchScope::Project)) { " checked" } else { "" };
        let mut content = format!(
            "<h1>{project_id}</h1><p>{}</p>
<nav aria-label=\"Project\"><a href=\"/wiki/{project_id}/rules\">Rules</a> · <a href=\"/wiki/{project_id}/tickets\">Tickets</a></nav>
<form method=\"get\" action=\"/wiki/{project_id}\">
<label>Search pages <input type=\"search\" name=\"q\" value=\"{query}\" maxlength=\"1024\"></label>
<button>Search</button>
<label><input type=\"checkbox\" name=\"scope\" value=\"project\"{checked}> This project only</label></form>",
            escape(&project.description)
        );
        if restarted {
            content.push_str("<p role=\"status\">Results changed. Showing the first page again.</p>");
        }
        if result.items.is_empty() {
            if query.is_empty() {
                content.push_str("<p>No pages found.</p>");
            } else {
                content.push_str(&format!(
                    "<p>No pages match this search. <a href=\"/wiki/{project_id}\">Browse recent pages</a></p>"
                ));
            }
        } else {
            content.push_str("<ul>");
            for hit in result.items {
                if let SearchHit::Entry {
                    project_id: owner, investigation_id, summary, recorded_at, preview, ..
                } = hit {
                    let investigation_id = escape(&investigation_id);
                    content.push_str(&format!(
                        "<li><a href=\"/wiki/{owner}/{investigation_id}\">{}</a> <small>{owner} · {}</small>",
                        escape(&summary),
                        escape(&recorded_at)
                    ));
                    if let Some(preview) = preview {
                        content.push_str(&format!("<p>{}</p>", escape(&preview)));
                    }
                    content.push_str("</li>");
                }
            }
            content.push_str("</ul>");
        }
        if let Some(cursor) = result.next_cursor {
            let scope = match scope {
                SearchScope::Project => "project",
                SearchScope::Shared => "shared",
                SearchScope::Related => "related",
                SearchScope::All => "all",
            };
            content.push_str(&format!(
                "<form method=\"get\" action=\"/wiki/{project_id}\">
<input type=\"hidden\" name=\"q\" value=\"{query}\">
<input type=\"hidden\" name=\"scope\" value=\"{scope}\">
<input type=\"hidden\" name=\"cursor\" value=\"{}\"><button>More pages</button></form>",
                escape(&cursor)
            ));
        }
        Ok(document(project_id, &content))
    })
    .await
}

#[derive(Deserialize)]
struct TicketListForm {
    status: Option<TicketStatus>,
    page: Option<u32>,
    generation: Option<i64>,
}

async fn project_tickets(
    State(wiki): State<Arc<Wiki>>,
    Path(project_id): Path<String>,
    form: std::result::Result<Query<TicketListForm>, QueryRejection>,
) -> PageResponse {
    let Query(form) = form.map_err(|_| PageError(StatusCode::BAD_REQUEST))?;
    if form.page == Some(0) {
        return Err(PageError(StatusCode::BAD_REQUEST));
    }
    wiki.read(move |conn, catalog| render_tickets(conn, catalog, &project_id, form))
        .await
}

fn render_tickets(
    conn: &Connection,
    catalog: &Catalog,
    project_id: &str,
    form: TicketListForm,
) -> Result<String> {
    let generation = tickets::generation(conn, project_id)?;
    let restarted = form
        .generation
        .is_some_and(|previous| previous != generation);
    let page = if restarted { 1 } else { form.page.unwrap_or(1) };
    let tickets = tickets::list(
        conn,
        catalog,
        project_id,
        None,
        form.status,
        TICKET_PAGE_SIZE + 1,
        (i64::from(page) - 1) * TICKET_PAGE_SIZE,
    )?;

    let mut content = project_link(project_id);
    let id = escape(project_id);
    let url = format!("/wiki/{id}/tickets");
    content.push_str("<h1>Tickets</h1><nav aria-label=\"Status\"><ul>");
    for status in [
        None,
        Some(TicketStatus::Open),
        Some(TicketStatus::InProgress),
        Some(TicketStatus::Blocked),
        Some(TicketStatus::Done),
    ] {
        let link = status.map_or_else(
            || url.clone(),
            |status| format!("{url}?status={}", status.as_str()),
        );
        let label = status.map_or("All tickets", status_label);
        let current = if status == form.status {
            " aria-current=\"page\""
        } else {
            ""
        };
        content.push_str(&format!("<li><a href=\"{link}\"{current}>{label}</a></li>"));
    }
    content.push_str("</ul></nav>");
    if restarted {
        content.push_str("<p role=\"status\">Tickets changed. Showing the first page again.</p>");
    }
    if tickets.is_empty() {
        content.push_str("<p>No tickets found.</p>");
    } else {
        content.push_str("<ul>");
        for ticket in tickets.iter().take(TICKET_PAGE_SIZE as usize) {
            let ticket_id = escape(&ticket.ticket_id);
            content.push_str(&format!(
                "<li><a href=\"/wiki/{id}/ticket?ticket_id={ticket_id}\">{ticket_id} · {}</a> <small>{}</small></li>",
                escape(&ticket.title),
                status_label(ticket.status),
            ));
        }
        content.push_str("</ul>");
    }

    let filter = form.status.map_or_else(String::new, |status| {
        format!("&amp;status={}", status.as_str())
    });
    let continuation = format!("{url}?generation={generation}{filter}&amp;page=");
    if page > 1 {
        content.push_str(&format!(
            "<p><a href=\"{continuation}{}\">Previous tickets</a></p>",
            page - 1
        ));
    }
    if tickets.len() > TICKET_PAGE_SIZE as usize
        && let Some(next_page) = page.checked_add(1)
    {
        content.push_str(&format!(
            "<p><a href=\"{continuation}{next_page}\">More tickets</a></p>"
        ));
    }
    Ok(document("Tickets", &content))
}

#[derive(Deserialize)]
struct TicketForm {
    ticket_id: String,
}

async fn ticket(
    State(wiki): State<Arc<Wiki>>,
    Path(project_id): Path<String>,
    form: std::result::Result<Query<TicketForm>, QueryRejection>,
) -> PageResponse {
    let Query(form) = form.map_err(|_| PageError(StatusCode::BAD_REQUEST))?;
    wiki.read(move |conn, catalog| {
        let ticket = tickets::list(conn, catalog, &project_id, Some(&form.ticket_id), None, 1, 0)?
            .into_iter()
            .next()
            .ok_or_else(memory::reference_missing)?;
        let project_id = escape(&ticket.project_id);
        let ticket_id = escape(&ticket.ticket_id);
        let title = escape(&ticket.title);
        let updated_at = escape(&ticket.updated_at);
        let content = format!(
            "<p><a href=\"/wiki/{project_id}/tickets\">Tickets in {project_id}</a></p>
<h1>{title}</h1><p><code>{ticket_id}</code> · {} · Revision {} · <time datetime=\"{updated_at}\">{updated_at}</time></p>
<pre>\n{}</pre>",
            status_label(ticket.status),
            ticket.revision,
            escape(&ticket.body)
        );
        Ok(document(&ticket.title, &content))
    })
    .await
}

fn project_link(project_id: &str) -> String {
    let id = escape(project_id);
    format!("<p><a href=\"/wiki/{id}\">{id}</a></p>")
}

fn status_label(status: TicketStatus) -> &'static str {
    match status {
        TicketStatus::Open => "Open",
        TicketStatus::InProgress => "In progress",
        TicketStatus::Blocked => "Blocked",
        TicketStatus::Done => "Done",
    }
}

#[derive(Deserialize)]
struct HistoryForm {
    before: Option<i64>,
}

async fn page(
    State(wiki): State<Arc<Wiki>>,
    Path((project_id, page_id)): Path<(String, String)>,
    Query(history): Query<HistoryForm>,
) -> PageResponse {
    wiki.read(move |conn, catalog| {
        let project = projects::resolve(conn, catalog, &project_id)?;
        memory::validate_uuid(&page_id)?;
        let id = memory::current_note_id(conn, &project, &page_id)?
            .ok_or_else(memory::reference_missing)?;
        read_page(conn, &project, &id, history.before, PageLocation::Current)
    })
    .await
}

async fn revision(
    State(wiki): State<Arc<Wiki>>,
    Path((project_id, entry_id)): Path<(String, String)>,
    Query(history): Query<HistoryForm>,
) -> PageResponse {
    wiki.read(move |conn, catalog| {
        let project = projects::resolve(conn, catalog, &project_id)?;
        read_page(
            conn,
            &project,
            &entry_id,
            history.before,
            PageLocation::Revision,
        )
    })
    .await
}

enum PageLocation {
    Current,
    Revision,
}

fn read_page(
    conn: &Connection,
    project: &Project,
    id: &str,
    before: Option<i64>,
    location: PageLocation,
) -> Result<String> {
    let Entry {
        investigation,
        timestamp,
        detail,
        ..
    } = memory::read_entry(conn, project, id)?;
    if detail.kind != EventKind::Note {
        return Err(memory::reference_missing());
    }
    let project_id = &project.id;
    let title = escape(&detail.summary);
    let escaped_investigation = escape(&investigation);
    let current_url = format!("/wiki/{project_id}/{escaped_investigation}");
    let (history_url, reference) = match location {
        PageLocation::Current => (current_url.clone(), format!("page:{escaped_investigation}")),
        PageLocation::Revision => (
            format!("/wiki/{project_id}/revision/{id}"),
            format!("entry:{id}"),
        ),
    };
    let timestamp = escape(&timestamp);
    let mut content = format!(
        "<p><a href=\"/wiki/{project_id}\">{project_id}</a></p>
<h1>{title}</h1><p>Saved at <time datetime=\"{timestamp}\">{timestamp}</time></p>
<p>MCP reference <code>{reference}</code> in <code>{project_id}</code></p>"
    );
    if matches!(location, PageLocation::Revision) {
        content.push_str(&format!(
            "<p>Saved revision · <a href=\"{current_url}\">Current page</a></p>"
        ));
    }
    if let Some(body) = detail.body {
        content.push_str("<pre>\n");
        content.push_str(&escape(&body));
        content.push_str("</pre>");
    }
    let mut statement = conn.prepare(
        "SELECT id, seq, recorded_at FROM entries
         WHERE investigation_id=?1 AND project_id=?2 AND kind='note' AND seq<?3
         ORDER BY seq DESC LIMIT ?4",
    )?;
    let revisions = statement
        .query_map(
            params![
                investigation,
                project_id,
                before.unwrap_or(i64::MAX),
                HISTORY_LIMIT as i64 + 1
            ],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    content.push_str("<h2>Revisions</h2>");
    if before.is_some() {
        content.push_str(&format!(
            "<p><a href=\"{history_url}\">Latest revisions</a></p>"
        ));
    }
    content.push_str("<ol>");
    for (revision_id, _, recorded_at) in revisions.iter().take(HISTORY_LIMIT) {
        let active = if revision_id == id && matches!(location, PageLocation::Revision) {
            " aria-current=\"page\""
        } else {
            ""
        };
        let revision_id = escape(revision_id);
        let recorded_at = escape(recorded_at);
        content.push_str(&format!(
            "<li><a href=\"/wiki/{project_id}/revision/{revision_id}\"{active}><time datetime=\"{recorded_at}\">{recorded_at}</time></a></li>"
        ));
    }
    content.push_str("</ol>");
    if let Some((_, next_before, _)) = revisions
        .get(HISTORY_LIMIT - 1)
        .filter(|_| revisions.len() > HISTORY_LIMIT)
    {
        content.push_str(&format!(
            "<p><a href=\"{history_url}?before={next_before}\">Older revisions</a></p>"
        ));
    }
    Ok(document(&detail.summary, &content))
}

fn document(title: &str, content: &str) -> String {
    format!(
        "<!doctype html>
<html lang=\"en\"><meta charset=\"utf-8\">
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">
<title>{} · Context MCP</title>
<style>body{{max-width:52rem;margin:2rem auto;padding:0 1rem;font:1rem/1.55 system-ui}}
pre{{white-space:pre-wrap;overflow-wrap:anywhere}} input{{font:inherit}}
nav ul{{display:flex;flex-wrap:wrap;gap:0.25rem 1rem;padding:0;list-style:none}} a[aria-current=page]{{font-weight:700}}</style>
<header><a href=\"/wiki/\">Context MCP Wiki</a></header>
<main>{content}</main></html>",
        escape(title)
    )
}

fn escape(text: &str) -> Cow<'_, str> {
    let Some(first_escaped) = text
        .bytes()
        .position(|byte| matches!(byte, b'&' | b'<' | b'>' | b'"' | b'\''))
    else {
        return Cow::Borrowed(text);
    };
    let mut output = String::with_capacity(text.len());
    output.push_str(&text[..first_escaped]);
    for character in text[first_escaped..].chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#39;"),
            _ => output.push(character),
        }
    }
    Cow::Owned(output)
}
