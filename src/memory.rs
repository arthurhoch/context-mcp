use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use uuid::Uuid;

use crate::{
    config::Project,
    error::{Error, Result},
    model::{
        CurrentStatus, EventDetail, EventKind, EvidenceInput, EvidenceLink, OpenItem, OpenMeta,
        Origin, Purpose, RecordOutput, RecordRequest,
    },
    page::{Page, Window, serialization_error},
    policy::{check_text, digest, prefix},
    source::read_evidence,
};

#[derive(Deserialize, Serialize)]
pub struct Snapshot {
    pub purpose: Purpose,
    pub origin: Origin,
    pub excerpt: String,
    pub sha256: String,
    root_hash: Option<String>,
}

pub struct Entry {
    pub sequence: i64,
    pub id: String,
    pub investigation: String,
    pub timestamp: String,
    pub detail: EventDetail,
}

impl Entry {
    // Queries selecting this type use the same order as ENTRY_FIELDS.
    pub fn map(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            sequence: row.get(0)?,
            id: row.get(1)?,
            investigation: row.get(2)?,
            timestamp: row.get(3)?,
            detail: stored_json(row, 4)?,
        })
    }
}

pub const ENTRY_FIELDS: &str = "e.seq, e.id, e.investigation_id, e.recorded_at, e.detail";

#[derive(Deserialize)]
pub(crate) struct EntrySummary {
    pub kind: EventKind,
    pub summary: String,
    pub version: Option<String>,
    pub verification: Option<String>,
}

pub(crate) fn stored_json<T: DeserializeOwned>(
    row: &rusqlite::Row<'_>,
    column: usize,
) -> rusqlite::Result<T> {
    let text = row.get_ref(column)?.as_str()?;
    serde_json::from_str(text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

pub fn record(
    conn: &mut Connection,
    project: &Project,
    request: RecordRequest,
) -> Result<RecordOutput> {
    validate(&request)?;
    let request_hash = digest(&serde_json::to_vec(&request).map_err(|_| serialization_error())?);
    if let Some(output) = replay(conn, &request, &request_hash)? {
        return Ok(output);
    }

    let snapshots = request
        .evidence
        .iter()
        .map(|input| capture(project, input))
        .collect::<Result<Vec<_>>>()?;
    let mut detail = EventDetail {
        kind: request.kind,
        supersedes: request.supersedes.clone(),
        summary: request.summary.clone(),
        question: request.question.clone(),
        answer: request.answer.clone(),
        keywords: request.keywords.clone(),
        version: request.version.clone(),
        verification: request.verification.clone(),
        body: None,
    };
    let mut serialized = serde_json::to_string(&detail).map_err(|_| serialization_error())?;
    if serialized.len() > 5_000 {
        return Err(Error::invalid(
            "Combined entry fields exceed 5000 encoded bytes.",
        ));
    }

    if let Some(body) = &request.body {
        detail.body = Some(body.clone());
        serialized = serde_json::to_string(&detail).map_err(|_| serialization_error())?;
    }
    let search_text = match &detail.body {
        Some(body) => format!("{}\n{body}", detail.summary),
        None => detail.summary.clone(),
    };

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(output) = replay(&tx, &request, &request_hash)? {
        return Ok(output);
    }
    let investigation = match &request.investigation_id {
        Some(id) => {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM investigations WHERE id=?1 AND project_id=?2)",
                params![id, project.id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(Error::new(
                    "INVESTIGATION_NOT_FOUND",
                    "Investigation does not exist in this project.",
                ));
            }
            id.clone()
        }
        None => {
            let id = fresh_id();
            tx.execute(
                "INSERT INTO investigations (id, project_id) VALUES (?1, ?2)",
                params![id, project.id],
            )?;
            id
        }
    };
    if let Some(id) = &request.supersedes {
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM entries WHERE id=?1 AND investigation_id=?2)",
            params![id, investigation],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(Error::invalid(
                "supersedes must identify an earlier entry in this investigation.",
            ));
        }
    }

    if request.kind == EventKind::Note
        && let Some(current) = current_note_id(&tx, project, &investigation)?
        && request.supersedes.as_ref() != Some(&current)
    {
        return Err(Error::new(
            "PAGE_CHANGED",
            "Open the current page and pass its entry_id as supersedes.",
        ));
    }

    let id = fresh_id();
    let (sequence, recorded_at) = tx.query_row(
        "INSERT INTO entries (id, project_id, investigation_id, idem_key, request_hash, kind, version, detail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) RETURNING seq, recorded_at",
        params![id, project.id, investigation, request.idempotency_key, request_hash, detail.kind.as_str(), detail.version, serialized],
        |row| Ok((row.get::<_, i64>(0)?, row.get(1)?)),
    )?;
    tx.execute(
        "INSERT INTO entry_fts(rowid, question, answer, keywords, summary, verification) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![sequence, detail.question, detail.answer, detail.keywords.join("\n"), search_text, detail.verification],
    )?;

    let mut evidence = Vec::new();
    for (index, snapshot) in snapshots.into_iter().enumerate() {
        let evidence_id = fresh_id();
        let payload = serde_json::to_string(&snapshot).map_err(|_| serialization_error())?;
        tx.execute(
            "INSERT INTO evidence (id, entry_id, ordinal, snapshot) VALUES (?1, ?2, ?3, ?4)",
            params![evidence_id, id, index as u32, payload],
        )?;
        evidence.push(EvidenceLink {
            reference_id: format!("evidence:{evidence_id}"),
            purpose: snapshot.purpose,
        });
    }
    tx.commit()?;
    Ok(RecordOutput {
        project_id: project.id.clone(),
        page_reference_id: page_reference(request.kind, &investigation),
        investigation_id: investigation,
        reference_id: format!("entry:{id}"),
        entry_id: id,
        sequence,
        recorded_at,
        replayed: false,
        evidence,
    })
}

fn replay(
    conn: &Connection,
    request: &RecordRequest,
    request_hash: &str,
) -> Result<Option<RecordOutput>> {
    let entry = conn.query_row(
        "SELECT seq, id, investigation_id, recorded_at, request_hash FROM entries WHERE project_id=?1 AND idem_key=?2",
        params![request.project_id, request.idempotency_key],
        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get(3)?, row.get::<_, String>(4)?)),
    ).optional()?;
    let Some((sequence, id, investigation_id, recorded_at, original_hash)) = entry else {
        return Ok(None);
    };
    if original_hash != request_hash {
        return Err(Error::new(
            "IDEMPOTENCY_CONFLICT",
            "This project already used the key with different content.",
        ));
    }
    let evidence = evidence_links(conn, &id)?;
    Ok(Some(RecordOutput {
        project_id: request.project_id.clone(),
        page_reference_id: page_reference(request.kind, &investigation_id),
        investigation_id,
        reference_id: format!("entry:{id}"),
        entry_id: id,
        sequence,
        recorded_at,
        replayed: true,
        evidence,
    }))
}

fn validate(request: &RecordRequest) -> Result<()> {
    check_text(&request.idempotency_key, 120, "idempotency_key")?;
    check_text(&request.summary, 1_400, "summary")?;
    optional_text(&request.body, 64 * 1024, "body")?;
    optional_text(&request.question, 800, "question")?;
    optional_text(&request.answer, 1_000, "answer")?;
    optional_text(&request.verification, 800, "verification")?;
    optional_text(&request.version, 100, "version")?;
    if request.keywords.len() > 8 || request.evidence.len() > 4 {
        return Err(Error::invalid(
            "Use at most eight keywords and four evidence excerpts.",
        ));
    }
    for keyword in &request.keywords {
        check_text(keyword, 96, "keyword")?;
    }
    if let Some(id) = &request.investigation_id {
        validate_uuid(id)?;
    }
    if let Some(id) = &request.supersedes {
        validate_uuid(id)?;
        if request.investigation_id.is_none() {
            return Err(Error::invalid(
                "supersedes requires an existing investigation_id.",
            ));
        }
    }

    let mut has_verification = false;
    for input in &request.evidence {
        match input {
            EvidenceInput::File {
                purpose,
                source_id,
                path,
                start_line,
                end_line,
                run_id,
            } => {
                has_verification |= *purpose == Purpose::Verification;
                check_text(source_id, 48, "source_id")?;
                crate::source::relative_path(path)?;
                end_of_range(*start_line, *end_line)?;
                optional_text(run_id, 100, "run_id")?;
            }
            EvidenceInput::Pasted {
                purpose,
                origin,
                text,
                version,
                run_id,
            } => {
                has_verification |= *purpose == Purpose::Verification;
                check_text(origin, 160, "origin")?;
                check_excerpt(text)?;
                optional_text(version, 100, "evidence version")?;
                optional_text(run_id, 100, "run_id")?;
            }
        }
    }
    if has_verification != request.verification.is_some()
        || (request.kind == EventKind::VerifiedFix && !has_verification)
    {
        return Err(Error::invalid(
            "Verification requires both an evidence item with purpose=verification and a description of what it demonstrated. Both are required for verified_fix.",
        ));
    }
    Ok(())
}

fn capture(project: &Project, input: &EvidenceInput) -> Result<Snapshot> {
    match input {
        EvidenceInput::File {
            purpose,
            source_id,
            path,
            start_line,
            end_line,
            run_id,
        } => {
            let source = project.sources.get(source_id).ok_or_else(|| {
                Error::new("SOURCE_NOT_FOUND", "Use a named source in this project.")
            })?;
            let path = crate::source::relative_path(path)?;
            let file = read_evidence(source, &path)?;
            let end_line = end_of_range(*start_line, *end_line)?;
            let lines: Vec<_> = file
                .text
                .lines()
                .skip(*start_line as usize - 1)
                .take((end_line - start_line + 1) as usize)
                .collect();
            if lines.len() != (end_line - start_line + 1) as usize {
                return Err(Error::invalid(
                    "The requested range is outside the source file.",
                ));
            }
            let excerpt = lines.join("\n");
            check_excerpt(&excerpt)?;
            Ok(Snapshot {
                purpose: *purpose,
                origin: Origin::File {
                    source_id: source_id.clone(),
                    path,
                    start_line: *start_line,
                    end_line,
                    version: source.version.clone(),
                    run_id: run_id.clone(),
                },
                excerpt,
                sha256: file.hash,
                root_hash: Some(digest(source.root.as_os_str().as_encoded_bytes())),
            })
        }
        EvidenceInput::Pasted {
            purpose,
            origin,
            text,
            version,
            run_id,
        } => Ok(Snapshot {
            purpose: *purpose,
            origin: Origin::Pasted {
                origin: origin.clone(),
                version: version.clone(),
                run_id: run_id.clone(),
            },
            excerpt: text.clone(),
            sha256: digest(text.as_bytes()),
            root_hash: None,
        }),
    }
}

fn end_of_range(start: u32, end: Option<u32>) -> Result<u32> {
    let end = end.unwrap_or(start);
    if start == 0 || end < start || end - start >= 40 {
        return Err(Error::invalid(
            "Select 1 to 40 lines using positive inclusive line numbers.",
        ));
    }
    Ok(end)
}

fn check_excerpt(excerpt: &str) -> Result<()> {
    check_text(excerpt, 2_000, "evidence excerpt")?;
    if excerpt.lines().count() > 40 {
        return Err(Error::invalid(
            "An evidence excerpt supports at most 40 lines.",
        ));
    }
    Ok(())
}

fn optional_text(value: &Option<String>, max: usize, field: &str) -> Result<()> {
    if let Some(value) = value {
        check_text(value, max, field)?;
    }
    Ok(())
}

pub fn snapshots(conn: &Connection, id: &str) -> Result<Vec<(String, Snapshot)>> {
    let mut stmt =
        conn.prepare("SELECT id, snapshot FROM evidence WHERE entry_id=?1 ORDER BY ordinal")?;
    let rows = stmt.query_map([id], read_snapshot)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn read_snapshot(row: &rusqlite::Row<'_>) -> rusqlite::Result<(String, Snapshot)> {
    Ok((row.get(0)?, stored_json(row, 1)?))
}

pub fn evidence_links(conn: &Connection, id: &str) -> Result<Vec<EvidenceLink>> {
    let mut query = conn.prepare(
        "SELECT id, snapshot -> '$.purpose' FROM evidence WHERE entry_id=?1 ORDER BY ordinal",
    )?;
    let links = query.query_map([id], |row| {
        let id: String = row.get(0)?;
        Ok(EvidenceLink {
            reference_id: format!("evidence:{id}"),
            purpose: stored_json(row, 1)?,
        })
    })?;
    Ok(links.collect::<rusqlite::Result<_>>()?)
}

pub fn page_reference(kind: EventKind, investigation: &str) -> Option<String> {
    (kind == EventKind::Note).then(|| format!("page:{investigation}"))
}

pub fn current_note_id(
    conn: &Connection,
    project: &Project,
    investigation: &str,
) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT id FROM entries WHERE investigation_id=?1 AND project_id=?2 AND kind='note'
             ORDER BY seq DESC LIMIT 1",
            params![investigation, project.id],
            |row| row.get(0),
        )
        .optional()?)
}

pub fn open_page(
    conn: &Connection,
    project: &Project,
    reference: &str,
    investigation: &str,
    page: crate::model::Pagination,
    include_timeline: bool,
) -> Result<Page<OpenItem, OpenMeta>> {
    validate_uuid(investigation)?;
    let id = current_note_id(conn, project, investigation)?.ok_or_else(reference_missing)?;
    open_entry(conn, project, reference, &id, page, include_timeline)
}

pub fn read_entry(conn: &Connection, project: &Project, id: &str) -> Result<Entry> {
    validate_uuid(id)?;
    conn.query_row(
        &format!("SELECT {ENTRY_FIELDS} FROM entries e WHERE id=?1 AND project_id=?2"),
        params![id, project.id],
        Entry::map,
    )
    .optional()?
    .ok_or_else(reference_missing)
}

pub fn open_entry(
    conn: &Connection,
    project: &Project,
    reference: &str,
    id: &str,
    page: crate::model::Pagination,
    include_timeline: bool,
) -> Result<Page<OpenItem, OpenMeta>> {
    let mut entry = read_entry(conn, project, id)?;
    let window = if include_timeline {
        let max_seq: i64 = conn.query_row(
            "SELECT max(seq) FROM entries WHERE investigation_id=?1",
            [&entry.investigation],
            |row| row.get(0),
        )?;
        Window::new(page, &(&project.id, reference, max_seq))?
    } else {
        Window::new(page, &(&project.id, reference, entry.sequence, false))?
    };
    let meta = OpenMeta {
        project_id: project.id.clone(),
        reference_id: reference.to_owned(),
        investigation_id: Some(entry.investigation.clone()),
    };
    let evidence = snapshots(conn, id)?;
    let body = entry.detail.body.take();
    let chunks = note_chunks(body.as_deref().unwrap_or_default());
    let text_end = 1 + chunks.clone().count();
    let offset = window.offset as usize;
    let fetch = window.fetch() as usize;
    let mut items = Vec::new();
    if offset == 0 {
        let links = evidence
            .iter()
            .map(|(id, snapshot)| EvidenceLink {
                reference_id: format!("evidence:{id}"),
                purpose: snapshot.purpose,
            })
            .collect();
        items.push(OpenItem::Entry {
            entry_id: entry.id,
            sequence: entry.sequence,
            recorded_at: entry.timestamp,
            detail: entry.detail,
            evidence: links,
        });
    }
    let evidence_end = text_end + evidence.len();
    items.extend(
        chunks
            .skip(offset.saturating_sub(1))
            .take(fetch - items.len())
            .map(|text| OpenItem::NoteText {
                text: text.to_owned(),
            }),
    );
    items.extend(
        evidence
            .into_iter()
            .skip(offset.saturating_sub(text_end))
            .take(fetch - items.len())
            .map(|(id, snapshot)| open_snapshot(project, id, snapshot)),
    );

    if include_timeline && items.len() < fetch {
        let mut query = conn.prepare(
            "SELECT id, seq, recorded_at, detail
             FROM entries WHERE investigation_id=?1 AND id<>?2 ORDER BY seq LIMIT ?3 OFFSET ?4",
        )?;
        let timeline = query.query_map(
            params![
                entry.investigation,
                id,
                (fetch - items.len()) as i64,
                offset.saturating_sub(evidence_end) as i64,
            ],
            |row| {
                let id: String = row.get(0)?;
                let detail: EntrySummary = stored_json(row, 3)?;
                Ok(OpenItem::TimelineEntry {
                    reference_id: format!("entry:{id}"),
                    sequence: row.get(1)?,
                    recorded_at: row.get(2)?,
                    kind: detail.kind,
                    summary: prefix(&detail.summary, 450).to_owned(),
                    version: detail.version,
                    verified: detail.verification.is_some(),
                })
            },
        )?;
        items.extend(timeline.collect::<rusqlite::Result<Vec<_>>>()?);
    }
    window.page(meta, items)
}

fn note_chunks(mut text: &str) -> impl Iterator<Item = &str> + Clone {
    std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        // JSON can escape the text, so each piece needs headroom below the page budget.
        let piece = prefix(text, 3_000);
        text = &text[piece.len()..];
        Some(piece)
    })
}

pub fn open_evidence(
    conn: &Connection,
    project: &Project,
    reference: &str,
    id: &str,
    page: crate::model::Pagination,
) -> Result<Page<OpenItem, OpenMeta>> {
    validate_uuid(id)?;
    let (evidence_id, snapshot) = conn.query_row(
        "SELECT v.id, v.snapshot FROM evidence v JOIN entries e ON e.id=v.entry_id WHERE v.id=?1 AND e.project_id=?2",
        params![id, project.id], read_snapshot,
    ).optional()?.ok_or_else(reference_missing)?;
    let window = Window::new(page, &(&project.id, &reference))?;
    let meta = OpenMeta {
        project_id: project.id.clone(),
        reference_id: reference.to_owned(),
        investigation_id: None,
    };
    window.page(meta, vec![open_snapshot(project, evidence_id, snapshot)])
}

fn open_snapshot(project: &Project, id: String, snapshot: Snapshot) -> OpenItem {
    let current_status = current_status(
        project,
        &snapshot.origin,
        &snapshot.sha256,
        snapshot.root_hash.as_deref(),
    );
    OpenItem::Evidence {
        reference_id: format!("evidence:{id}"),
        purpose: snapshot.purpose,
        origin: snapshot.origin,
        excerpt: snapshot.excerpt,
        sha256: snapshot.sha256,
        current_status,
    }
}

pub fn current_status(
    project: &Project,
    origin: &Origin,
    hash: &str,
    root_hash: Option<&str>,
) -> CurrentStatus {
    let Origin::File {
        source_id,
        path,
        version,
        ..
    } = origin
    else {
        return CurrentStatus::NotApplicable;
    };
    let Some(source) = project.sources.get(source_id) else {
        return CurrentStatus::Unavailable;
    };
    if root_hash.is_some_and(|old| old != digest(source.root.as_os_str().as_encoded_bytes())) {
        return CurrentStatus::Changed;
    }
    match read_evidence(source, path) {
        Ok(text) if text.hash == hash && &source.version == version => CurrentStatus::Matches,
        Ok(_) => CurrentStatus::Changed,
        Err(error) if error.code == "SOURCE_MISSING" => CurrentStatus::Missing,
        Err(_) => CurrentStatus::Unavailable,
    }
}

pub fn reference_missing() -> Error {
    Error::new(
        "REFERENCE_NOT_FOUND",
        "Reference does not exist in this project. Search again for indexed file references.",
    )
}

pub fn validate_uuid(id: &str) -> Result<()> {
    if Uuid::parse_str(id).is_ok_and(|parsed| parsed.to_string() == id) {
        return Ok(());
    }
    Err(Error::invalid("Use a canonical ID from a tool result."))
}

fn fresh_id() -> String {
    Uuid::new_v4().to_string()
}
