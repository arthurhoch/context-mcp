use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;

use crate::{
    config::Project,
    error::{Error, Result},
    memory::{current_status, reference_missing},
    model::{IndexState, OpenItem, OpenMeta, Origin, Pagination, ProjectIndex},
    page::{Page, Window},
    policy::prefix,
    source::{SourceTree, source_changed},
};

const CHUNK_BYTES: usize = 1_200;
const MAX_SCAN_BYTES: u64 = 256 * 1024 * 1024;
const MAX_CHANGED_BYTES: usize = 128 * 1024 * 1024;

#[derive(Serialize)]
pub struct IndexReport {
    pub project_id: String,
    pub indexed_at: String,
    pub indexed_files: u32,
    pub indexed_chunks: u32,
    pub changed_files: usize,
    pub removed_files: usize,
    pub skipped_files: u32,
}

pub struct Manifest {
    pub config_hash: String,
    pub tree_hash: String,
    pub generation: i64,
    pub timestamp: String,
    pub files: u32,
    pub chunks: u32,
    pub skipped: u32,
}

struct Chunk<'a> {
    start: u32,
    end: u32,
    text: &'a str,
}

struct Pending {
    source: String,
    path: String,
    hash: String,
    text: String,
    version: Option<String>,
}

pub fn manifest(conn: &Connection, project: &Project) -> Result<Option<Manifest>> {
    Ok(conn.query_row(
        "SELECT config_hash, tree_hash, generation, indexed_at, files, chunks, skipped FROM index_state WHERE project_id=?1",
        [&project.id],
        |row| Ok(Manifest {
            config_hash: row.get(0)?,
            tree_hash: row.get(1)?,
            generation: row.get(2)?,
            timestamp: row.get(3)?,
            files: row.get(4)?,
            chunks: row.get(5)?,
            skipped: row.get(6)?,
        }),
    ).optional()?)
}

impl Manifest {
    pub fn status(&self, project: &Project) -> ProjectIndex {
        let (index_state, index_reason) = if self.config_hash != project.fingerprint {
            (IndexState::Stale, Some("CONFIG_CHANGED"))
        } else {
            match SourceTree::open(project).and_then(|tree| tree.scan()) {
                Ok((_, hash)) if self.tree_hash != hash => {
                    (IndexState::Stale, Some("SOURCE_CHANGED"))
                }
                Ok(_) if self.chunks == 0 => (IndexState::Empty, None),
                Ok(_) => (IndexState::Ready, None),
                Err(error) => (IndexState::Unavailable, Some(error.code)),
            }
        };
        ProjectIndex {
            project_id: project.id.clone(),
            index_state,
            index_reason,
            indexed_at: Some(self.timestamp.clone()),
            indexed_files: self.files,
            indexed_chunks: self.chunks,
            skipped_files: self.skipped,
        }
    }
}

pub fn update(conn: &mut Connection, project: &Project, rebuild: bool) -> Result<IndexReport> {
    let manifest_before = manifest(conn, project)?;
    let old_generation = manifest_before.as_ref().map(|state| state.generation);
    let reuse = !rebuild
        && manifest_before
            .as_ref()
            .is_some_and(|state| state.config_hash == project.fingerprint);
    let mut old_files = old_files(conn, project)?;
    let source = SourceTree::open(project)?;
    let (candidates, tree_hash) = source.scan()?;
    let mut pending = Vec::new();
    let mut scan_bytes = 0;
    let mut changed_bytes = 0;
    let mut skipped = 0;
    let mut indexed = 0;
    let mut changed_ids = Vec::new();

    for item in candidates {
        if item.size_for_scan() > MAX_SCAN_BYTES - scan_bytes {
            return Err(index_limit());
        }
        scan_bytes += item.size_for_scan();
        let Some(file) = source.read(&item)? else {
            skipped += 1;
            continue;
        };
        if file.text.trim().is_empty() {
            skipped += 1;
            continue;
        }
        indexed += 1;
        if let Some((id, hash)) = old_files.remove(&(item.source.id.clone(), item.path.clone())) {
            if reuse && hash == file.hash {
                continue;
            }
            changed_ids.push(id);
        }
        changed_bytes += file.text.len();
        if changed_bytes > MAX_CHANGED_BYTES {
            return Err(index_limit());
        }
        pending.push(Pending {
            source: item.source.id.clone(),
            path: item.path,
            hash: file.hash,
            text: file.text,
            version: item.source.version.clone(),
        });
    }

    if SourceTree::open(project)?.scan()?.1 != tree_hash {
        return Err(source_changed());
    }

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if manifest(&tx, project)?.map(|state| state.generation) != old_generation {
        return Err(Error::new(
            "INDEX_CHANGED",
            "Another process indexed the project. Run indexing again.",
        ));
    }
    for id in changed_ids
        .into_iter()
        .chain(old_files.values().map(|(id, _)| *id))
    {
        tx.execute(
            "DELETE FROM file_fts WHERE rowid IN (SELECT id FROM indexed_chunks WHERE file_id=?1)",
            [id],
        )?;
        tx.execute("DELETE FROM indexed_chunks WHERE file_id=?1", [id])?;
        tx.execute("DELETE FROM indexed_files WHERE id=?1", [id])?;
    }
    {
        let mut add_file = tx.prepare("INSERT INTO indexed_files(project_id, source_id, path, sha256, version) VALUES (?1, ?2, ?3, ?4, ?5)")?;
        let mut add_chunk = tx.prepare(
            "INSERT INTO indexed_chunks(file_id, start_line, end_line) VALUES (?1, ?2, ?3)",
        )?;
        let mut add_text =
            tx.prepare("INSERT INTO file_fts(rowid, path, body) VALUES (?1, ?2, ?3)")?;
        for file in &pending {
            let id = add_file.insert(params![
                project.id,
                file.source,
                file.path,
                file.hash,
                file.version
            ])?;
            for chunk in chunks(&file.text) {
                let row_id = add_chunk.insert(params![id, chunk.start, chunk.end])?;
                add_text.execute(params![row_id, file.path, chunk.text])?;
            }
        }
    }

    let count: u32 = tx.query_row(
        "SELECT count(*) FROM indexed_chunks c JOIN indexed_files f ON f.id=c.file_id WHERE f.project_id=?1",
        [&project.id], |row| row.get(0),
    )?;
    let indexed_at = tx.query_row(
        "INSERT INTO index_state(project_id, config_hash, tree_hash, generation, indexed_at, files, chunks, skipped)
         VALUES (?1, ?2, ?3, ?4, strftime('%Y-%m-%dT%H:%M:%fZ','now'), ?5, ?6, ?7)
         ON CONFLICT(project_id) DO UPDATE SET config_hash=excluded.config_hash, tree_hash=excluded.tree_hash,
             generation=excluded.generation, indexed_at=excluded.indexed_at,
             files=excluded.files, chunks=excluded.chunks, skipped=excluded.skipped
         RETURNING indexed_at",
        params![project.id, project.fingerprint, tree_hash, old_generation.unwrap_or(0) + 1, indexed, count, skipped],
        |row| row.get(0),
    )?;
    tx.commit()?;
    Ok(IndexReport {
        project_id: project.id.clone(),
        indexed_at,
        indexed_files: indexed,
        indexed_chunks: count,
        changed_files: pending.len(),
        removed_files: old_files.len(),
        skipped_files: skipped,
    })
}

type FileKeys = BTreeMap<(String, String), (i64, String)>;

fn old_files(conn: &Connection, project: &Project) -> Result<FileKeys> {
    let mut stmt =
        conn.prepare("SELECT source_id, path, id, sha256 FROM indexed_files WHERE project_id=?1")?;
    let files = stmt.query_map([&project.id], |row| {
        Ok(((row.get(0)?, row.get(1)?), (row.get(2)?, row.get(3)?)))
    })?;
    Ok(files.collect::<rusqlite::Result<_>>()?)
}

fn index_limit() -> Error {
    Error::new(
        "INDEX_LIMIT",
        "Index scan exceeds 256 MiB of input or 128 MiB of changed text. Narrow the configured sources.",
    )
}

fn chunks(text: &str) -> Vec<Chunk<'_>> {
    let mut chunks: Vec<Chunk<'_>> = Vec::new();
    let mut offset = 0;
    let mut chunk_start = 0;
    let mut first_line = 1;
    let mut last_line = 0;
    for (line_number, line) in (1..).zip(text.split_inclusive('\n')) {
        if offset > chunk_start && offset - chunk_start + line.len() > CHUNK_BYTES {
            chunks.push(Chunk {
                start: first_line,
                end: last_line,
                text: &text[chunk_start..offset],
            });
            chunk_start = offset;
        }
        if offset == chunk_start {
            first_line = line_number;
        }
        let mut remaining = line;
        while remaining.len() > CHUNK_BYTES {
            let part = prefix(remaining, CHUNK_BYTES);
            chunks.push(Chunk {
                start: line_number,
                end: line_number,
                text: part,
            });
            offset += part.len();
            chunk_start = offset;
            remaining = &remaining[part.len()..];
        }
        offset += remaining.len();
        last_line = line_number;
    }
    if offset > chunk_start {
        chunks.push(Chunk {
            start: first_line,
            end: last_line,
            text: &text[chunk_start..offset],
        });
    }
    chunks
}

pub fn open_file(
    conn: &Connection,
    project: &Project,
    reference: &str,
    id: &str,
    page: Pagination,
) -> Result<Page<OpenItem, OpenMeta>> {
    let id = id
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| Error::invalid("Use a reference_id from search_context."))?;
    let state = manifest(conn, project)?
        .filter(|state| state.config_hash == project.fingerprint)
        .ok_or_else(reference_missing)?;
    let (origin, hash, excerpt) = conn.query_row(
        "SELECT f.source_id, f.path, c.start_line, c.end_line, f.version, f.sha256, file_fts.body
         FROM indexed_chunks c JOIN indexed_files f ON f.id=c.file_id JOIN file_fts ON file_fts.rowid=c.id
         WHERE c.id=?1 AND f.project_id=?2",
        params![id, project.id],
        |row| Ok((
            Origin::File {
                source_id: row.get(0)?, path: row.get(1)?, start_line: row.get(2)?, end_line: row.get(3)?,
                version: row.get(4)?, run_id: None,
            },
            row.get::<_, String>(5)?, row.get(6)?,
        )),
    ).optional()?.ok_or_else(reference_missing)?;
    let window = Window::new(page, &(&project.id, reference, state.generation))?;
    let current_status = current_status(project, &origin, &hash, None);
    let item = OpenItem::IndexedFile {
        reference_id: reference.to_owned(),
        origin,
        sha256: hash,
        excerpt,
        current_status,
    };
    let meta = OpenMeta {
        project_id: project.id.clone(),
        reference_id: reference.to_owned(),
        investigation_id: None,
    };
    window.page(meta, vec![item])
}
