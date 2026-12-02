mod vocabulary;

use std::{borrow::Cow, collections::HashSet};

use rusqlite::{Connection, params};
use serde::Serialize;

use crate::{
    config::{Catalog, Project},
    error::{Error, Result},
    index::manifest,
    memory::{EntrySummary, evidence_links, page_reference, stored_json},
    model::{IndexState, ProjectIndex, SearchHit, SearchMeta, SearchRequest, SearchScope},
    page::{Page, Window, serialization_error},
    policy::{check_text, prefix},
    projects,
};

const MATCHES: &str = "
    WITH
    search_projects AS MATERIALIZED (
        SELECT json_extract(value, '$.project_id') AS project_id,
               json_extract(value, '$.include_files') AS include_files,
               key AS scope_order
        FROM json_each(?3)
    ),
    matching_entries AS MATERIALIZED (
        SELECT e.seq AS id, e.kind, e.project_id, p.scope_order,
               bm25(entry_fts, 2.0, 3.0, 5.0, 2.0, 1.0) AS score
        FROM entry_fts JOIN entries e ON e.seq=entry_fts.rowid
        JOIN search_projects p ON p.project_id=e.project_id
        WHERE entry_fts MATCH ?11 AND (?4 IS NULL OR e.version=?4)
          AND (?9 IS NULL OR e.kind=?9)
          AND (e.kind='note' OR ?1=?11 OR e.seq IN (
              SELECT rowid FROM entry_fts WHERE entry_fts MATCH ?1
          ))
          AND (e.kind <> 'note' OR NOT EXISTS (
              SELECT 1 FROM entries newer WHERE newer.investigation_id=e.investigation_id
                AND newer.kind='note' AND newer.seq>e.seq
          ))
    ),
    matching_chunks AS MATERIALIZED (
        SELECT c.id, c.file_id, f.path, c.start_line, f.project_id, p.scope_order,
               bm25(file_fts, 4.0, 1.0) AS score
        FROM file_fts JOIN indexed_chunks c ON c.id=file_fts.rowid JOIN indexed_files f ON f.id=c.file_id
        JOIN search_projects p ON p.project_id=f.project_id
        WHERE ?10 AND p.include_files AND file_fts MATCH ?1 AND (?4 IS NULL OR f.version=?4)
    ),
    ranked_chunks AS (
        SELECT *,
            CASE
                WHEN lower(path)=?5 OR substr(lower(path), -length(?5)-1)='/' || ?5 THEN 46
                WHEN ?1=?2 THEN 32
                WHEN id IN (SELECT rowid FROM file_fts WHERE file_fts MATCH ?2) THEN 32
                ELSE 0
            END
            + CASE WHEN ?1=?8 THEN 4
                   WHEN id IN (SELECT rowid FROM file_fts WHERE file_fts MATCH ?8) THEN 4
                   ELSE 0 END AS relevance
        FROM matching_chunks
    ),
    one_chunk_per_file AS (
        SELECT *, row_number() OVER (PARTITION BY file_id ORDER BY relevance DESC, score, start_line, id) AS choice
        FROM ranked_chunks
    ),
    matches AS (
        SELECT 1 AS entry, id, project_id, scope_order, score,
            CASE WHEN ?1=?2 THEN 32
                 WHEN id IN (SELECT rowid FROM entry_fts WHERE entry_fts MATCH ?2) THEN 32
                 ELSE 0 END
            + CASE WHEN ?1=?8 THEN 4
                   WHEN id IN (SELECT rowid FROM entry_fts WHERE entry_fts MATCH ?8) THEN 4
                   ELSE 0 END
            + CASE kind
                WHEN 'verified_fix' THEN 26
                WHEN 'diagnosis' THEN 24
                WHEN 'correction' THEN 20
                WHEN 'contradiction' THEN 20
                WHEN 'decision' THEN 16
                ELSE 8
            END
            + CASE WHEN kind<>'note' OR ?12 IS NULL THEN 0
                   WHEN id IN (SELECT rowid FROM entry_fts WHERE entry_fts MATCH ?12) THEN 12
                   ELSE 0 END AS relevance
        FROM matching_entries
        UNION ALL
        SELECT 0, id, project_id, scope_order, score, relevance FROM one_chunk_per_file WHERE choice=1
    )
    SELECT entry, id, project_id FROM matches
    ORDER BY relevance DESC, score, scope_order, entry DESC, id DESC LIMIT ?6 OFFSET ?7";

const RECENT_ENTRIES: &str = "
    SELECT 1, e.seq, e.project_id
    FROM json_each(?1) p JOIN entries e ON e.project_id=json_extract(p.value, '$.project_id')
    WHERE (?2 IS NULL OR e.version=?2) AND (?3 IS NULL OR e.kind=?3)
      AND (e.kind <> 'note' OR NOT EXISTS (
          SELECT 1 FROM entries newer WHERE newer.investigation_id=e.investigation_id
            AND newer.kind='note' AND newer.seq>e.seq
      ))
    ORDER BY e.seq DESC LIMIT ?4 OFFSET ?5";

const ENTRY_HIT: &str = "
    SELECT e.id, e.investigation_id, e.recorded_at, e.detail,
           CASE WHEN e.kind='note' AND ?2 IS NOT NULL THEN (
               SELECT snippet(entry_fts, 3, '', '', ' … ', 24)
               FROM entry_fts WHERE rowid=e.seq AND entry_fts MATCH ?2
           ) END
    FROM entries e WHERE e.seq=?1";

const FILE_HIT: &str = "
    SELECT f.source_id, f.path, f.version, c.start_line, c.end_line,
           snippet(file_fts, 1, '', '', ' … ', 35)
    FROM indexed_chunks c JOIN indexed_files f ON f.id=c.file_id JOIN file_fts ON file_fts.rowid=c.id
    WHERE c.id=?1 AND file_fts MATCH ?2";

#[derive(Serialize)]
struct SearchTarget<'a> {
    project_id: &'a str,
    include_files: bool,
}

pub fn search(
    conn: &Connection,
    catalog: &Catalog,
    project: &Project,
    request: SearchRequest,
) -> Result<Page<SearchHit, SearchMeta>> {
    let terms = request
        .query
        .as_deref()
        .map(|query| {
            check_text(query, 1_024, "query")?;
            query_terms(query)
        })
        .transpose()?;
    if let Some(version) = &request.version {
        check_text(version, 100, "version")?;
    }
    let targets = search_projects(conn, catalog, project, request.scope)?;
    let kind = request.kind.map(|kind| kind.as_str());
    let search_files = terms.is_some() && kind.is_none();

    // FTS5's BM25 statistics cover the full corpus. Invalidate cursors when
    // its ranking can change, including after writes to other projects.
    let corpus: (i64, i64) = conn.query_row(
        "SELECT (SELECT coalesce(max(seq), 0) FROM entries),
                CASE WHEN ?1 THEN (SELECT coalesce(sum(generation), 0) FROM index_state) ELSE 0 END",
        [search_files],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let origin = index_status(conn, project, search_files)?;
    let searched_projects = targets
        .into_iter()
        .map(|target| {
            if target.id == project.id {
                Ok(origin.clone())
            } else {
                index_status(conn, &target, search_files)
            }
        })
        .collect::<Result<Vec<_>>>()?;
    let meta = SearchMeta {
        origin,
        scope: request.scope,
        searched_projects,
    };
    let targets: Vec<_> = meta
        .searched_projects
        .iter()
        .map(|target| SearchTarget {
            project_id: &target.project_id,
            include_files: matches!(target.index_state, IndexState::Ready),
        })
        .collect();
    // The FTS table can be the outer loop of the file join. Guard the whole
    // branch so searches restricted to entries avoid scanning file matches.
    let include_files = targets.iter().any(|target| target.include_files);
    let targets = serde_json::to_string(&targets).map_err(|_| serialization_error())?;
    let window = Window::new(
        request.page,
        &(
            &project.id,
            &request.query,
            &request.version,
            request.scope,
            kind,
            &targets,
            corpus,
            terms
                .as_ref()
                .map(|terms| (&terms.pages, &terms.translated_all)),
        ),
    )?;
    let mut statement = conn.prepare(if terms.is_some() {
        MATCHES
    } else {
        RECENT_ENTRIES
    })?;
    let read_match = |row: &rusqlite::Row<'_>| {
        Ok((
            row.get::<_, bool>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
        ))
    };
    let matches = match &terms {
        Some(terms) => {
            let name = request
                .query
                .as_deref()
                .unwrap_or_default()
                .trim()
                .replace('\\', "/")
                .to_ascii_lowercase();
            statement.query_map(
                params![
                    terms.any,
                    terms.all,
                    targets,
                    request.version,
                    name,
                    window.fetch(),
                    window.offset,
                    terms.phrase,
                    kind,
                    include_files,
                    terms.pages,
                    terms.translated_all,
                ],
                read_match,
            )?
        }
        None => statement.query_map(
            params![
                targets,
                request.version,
                kind,
                window.fetch(),
                window.offset
            ],
            read_match,
        )?,
    };

    let mut result = Vec::new();
    for hit in matches {
        let (entry, id, project_id) = hit?;
        let hit = if entry {
            let (entry_id, investigation_id, recorded_at, detail, excerpt) =
                conn.prepare_cached(ENTRY_HIT)?.query_row(
                    params![id, terms.as_ref().map(|terms| &terms.pages)],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get(2)?,
                            stored_json::<EntrySummary>(row, 3)?,
                            row.get::<_, Option<String>>(4)?,
                        ))
                    },
                )?;
            let preview = excerpt.and_then(|excerpt| note_preview(&excerpt, &detail.summary));
            SearchHit::Entry {
                project_id,
                reference_id: format!("entry:{entry_id}"),
                page_reference_id: page_reference(detail.kind, &investigation_id),
                investigation_id,
                kind: detail.kind,
                summary: detail.summary,
                preview,
                version: detail.version,
                verification: detail.verification,
                recorded_at,
                evidence: evidence_links(conn, &entry_id)?,
            }
        } else {
            conn.prepare_cached(FILE_HIT)?.query_row(
                params![id, terms.as_ref().map(|terms| &terms.any)],
                |row| {
                    let body = row.get_ref(5)?.as_str()?;
                    Ok(SearchHit::IndexedFile {
                        project_id,
                        reference_id: format!("file:{id}"),
                        source_id: row.get(0)?,
                        path: row.get(1)?,
                        version: row.get(2)?,
                        start_line: row.get(3)?,
                        end_line: row.get(4)?,
                        preview: prefix(body, 440).to_owned(),
                    })
                },
            )?
        };
        result.push(hit);
    }
    window.page(meta, result)
}

fn note_preview(excerpt: &str, title: &str) -> Option<String> {
    let preview = excerpt
        .strip_prefix(title)
        .and_then(|suffix| suffix.strip_prefix('\n'))
        .unwrap_or(excerpt)
        .trim();
    (!preview.is_empty() && preview != title).then(|| prefix(preview, 360).to_owned())
}

fn search_projects<'a>(
    conn: &Connection,
    catalog: &'a Catalog,
    origin: &'a Project,
    scope: SearchScope,
) -> Result<Vec<Cow<'a, Project>>> {
    if matches!(scope, SearchScope::Project) {
        return Ok(vec![Cow::Borrowed(origin)]);
    }

    let settings = projects::search_scope(conn, catalog, origin)?;
    let mut targets = Vec::new();
    if matches!(scope, SearchScope::All) {
        targets.push(Cow::Borrowed(origin));
    }
    if matches!(scope, SearchScope::All | SearchScope::Shared) {
        match settings.shared_context {
            Some(id) if id == origin.id => {
                if targets.is_empty() {
                    targets.push(Cow::Borrowed(origin));
                }
            }
            Some(id) => {
                targets.push(projects::resolve(conn, catalog, &id)?);
            }
            None if matches!(scope, SearchScope::Shared) => {
                return Err(Error::new(
                    "SHARED_CONTEXT_NOT_CONFIGURED",
                    "The catalog has no shared_context project.",
                ));
            }
            _ => {}
        }
    }
    if matches!(scope, SearchScope::All | SearchScope::Related) {
        for id in settings.related_projects {
            if !targets.iter().any(|project| project.id == id) {
                targets.push(projects::resolve(conn, catalog, &id)?);
            }
        }
    }
    Ok(targets)
}

fn index_status(conn: &Connection, project: &Project, search_files: bool) -> Result<ProjectIndex> {
    let indexed = if search_files {
        manifest(conn, project)?
    } else {
        None
    };
    Ok(indexed.map_or_else(
        || ProjectIndex {
            project_id: project.id.clone(),
            index_state: if search_files {
                IndexState::NotIndexed
            } else {
                IndexState::NotSearched
            },
            index_reason: None,
            indexed_at: None,
            indexed_files: 0,
            indexed_chunks: 0,
            skipped_files: 0,
        },
        |manifest| manifest.status(project),
    ))
}

struct QueryTerms {
    any: String,
    all: String,
    phrase: String,
    pages: String,
    translated_all: Option<String>,
}

fn query_terms(text: &str) -> Result<QueryTerms> {
    let mut seen = HashSet::new();
    let terms: Vec<_> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|term| !term.is_empty())
        .map(str::to_lowercase)
        .collect();
    const STOP: &[&str] = &[
        "a",
        "an",
        "and",
        "as",
        "com",
        "como",
        "da",
        "de",
        "do",
        "dos",
        "e",
        "em",
        "esse",
        "este",
        "for",
        "from",
        "i",
        "in",
        "is",
        "ja",
        "já",
        "my",
        "no",
        "na",
        "o",
        "of",
        "os",
        "para",
        "por",
        "que",
        "the",
        "this",
        "to",
        "um",
        "uma",
        "was",
        "why",
        "with",
        "aconteceu",
        "already",
        "did",
        "erro",
        "error",
        "ever",
        "had",
        "have",
        "houve",
        "issue",
        "ocorreu",
        "problema",
        "teve",
        "tivemos",
    ];
    let mut useful: Vec<_> = terms
        .iter()
        .map(String::as_str)
        .filter(|term| !STOP.contains(term))
        .filter(|term| seen.insert(*term))
        .collect();
    if useful.is_empty() {
        useful.extend(terms.iter().map(String::as_str));
    }
    if useful.is_empty() {
        return Err(Error::invalid(
            "query must contain at least one word or identifier.",
        ));
    }
    useful.truncate(32);
    let quoted: Vec<_> = useful.iter().map(|term| format!("\"{term}\"")).collect();
    let phrase_words = &terms[..terms.len().min(32)];
    let literal: Vec<_> = phrase_words.iter().map(String::as_str).collect();
    let phrase = format!("\"{}\"", literal.join(" "));
    let any = quoted.join(" OR ");
    let groups = vocabulary::translation_groups(phrase_words, &useful);
    let (pages, translated_all) = if groups.is_empty() {
        (any.clone(), None)
    } else {
        (
            format!("{any} OR {}", groups.join(" OR ")),
            Some(groups.join(" AND ")),
        )
    };
    Ok(QueryTerms {
        any,
        all: quoted.join(" AND "),
        phrase,
        pages,
        translated_all,
    })
}
