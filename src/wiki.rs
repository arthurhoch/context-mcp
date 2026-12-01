use std::{borrow::Cow, sync::Arc};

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
    memory::{self, Entry},
    model::{EventKind, Pagination, SearchHit, SearchRequest, SearchScope},
    search,
    storage::Storage,
};

const HISTORY_LIMIT: usize = 30;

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
        .route("/wiki/{project}", get(space))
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
        project_id: String,
        render: impl FnOnce(&Connection, &Catalog, &Project) -> Result<String> + Send + 'static,
    ) -> PageResponse {
        let permit = self
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| PageError(StatusCode::SERVICE_UNAVAILABLE))?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let project = self.catalog.project(&project_id)?;
            let mut conn = Storage::read_existing(&self.catalog.storage)?;
            let view = conn.transaction()?;
            render(&view, &self.catalog, project)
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

async fn home(State(wiki): State<Arc<Wiki>>) -> Html<String> {
    let mut content = String::from("<h1>Projects</h1><ul>");
    for project in wiki.catalog.projects.values() {
        content.push_str(&format!(
            "<li><a href=\"/wiki/{}\">{}</a> — {}</li>",
            project.id,
            project.id,
            escape(&project.description)
        ));
    }
    content.push_str("</ul>");
    Html(document("Projects", &content))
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
    wiki.read(project_id, move |conn, catalog, project| {
        let query = form.q.as_deref().map(str::trim).unwrap_or_default();
        let scope = form.scope.unwrap_or(SearchScope::Project);
        let search_page = |cursor| {
            search::search(
                conn,
                catalog,
                project,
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
        let checked = if matches!(scope, SearchScope::All) { " checked" } else { "" };
        let mut content = format!(
            "<h1>{project_id}</h1><p>{}</p>
<form method=\"get\" action=\"/wiki/{project_id}\">
<label>Search pages <input type=\"search\" name=\"q\" value=\"{query}\" maxlength=\"1024\"></label>
<button>Search</button>
<label><input type=\"checkbox\" name=\"scope\" value=\"all\"{checked}> Include shared and related projects</label></form>",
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
struct HistoryForm {
    before: Option<i64>,
}

async fn page(
    State(wiki): State<Arc<Wiki>>,
    Path((project_id, page_id)): Path<(String, String)>,
    Query(history): Query<HistoryForm>,
) -> PageResponse {
    wiki.read(project_id, move |conn, _, project| {
        memory::validate_uuid(&page_id)?;
        let id = memory::current_note_id(conn, project, &page_id)?
            .ok_or_else(memory::reference_missing)?;
        read_page(conn, project, &id, history.before, PageLocation::Current)
    })
    .await
}

async fn revision(
    State(wiki): State<Arc<Wiki>>,
    Path((project_id, entry_id)): Path<(String, String)>,
    Query(history): Query<HistoryForm>,
) -> PageResponse {
    wiki.read(project_id, move |conn, _, project| {
        read_page(
            conn,
            project,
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
pre{{white-space:pre-wrap;overflow-wrap:anywhere}} input{{font:inherit}}</style>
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
