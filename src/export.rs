use std::io::{self, Write};

use rusqlite::{Connection, params};

use crate::{
    config::Project,
    error::{Error, Result},
    memory::{ENTRY_FIELDS, Entry, Snapshot, snapshots, validate_uuid},
    model::Origin,
};

pub fn investigation(
    conn: &Connection,
    project: &Project,
    id: &str,
    output: &mut impl Write,
) -> Result<()> {
    validate_uuid(id)?;
    let mut statement = conn.prepare(&format!(
        "SELECT {ENTRY_FIELDS} FROM entries e
         WHERE e.investigation_id=?1 AND e.project_id=?2 ORDER BY e.seq"
    ))?;
    let mut rows = statement.query(params![id, project.id])?;
    let first = rows.next()?.ok_or_else(|| {
        Error::new(
            "INVESTIGATION_NOT_FOUND",
            "Investigation does not exist in this project.",
        )
    })?;

    writeln!(output, "# Investigação {id}\n")?;
    field(output, "Projeto", &project.id)?;
    writeln!(output, "\n## Linha do tempo")?;
    write_entry(conn, Entry::map(first)?, output)?;
    while let Some(row) = rows.next()? {
        write_entry(conn, Entry::map(row)?, output)?;
    }
    output.flush()?;
    Ok(())
}

fn write_entry(conn: &Connection, entry: Entry, output: &mut impl Write) -> Result<()> {
    let detail = entry.detail;
    writeln!(
        output,
        "\n### {} · {}\n",
        entry.sequence,
        detail.kind.as_str()
    )?;
    field(output, "Referência", &format!("entry:{}", entry.id))?;
    field(output, "Data (UTC)", &entry.timestamp)?;
    field(
        output,
        "Versão do registro",
        detail.version.as_deref().unwrap_or("desconhecida"),
    )?;
    if let Some(id) = detail.supersedes {
        field(output, "Revisa", &format!("entry:{id}"))?;
    }
    if !detail.keywords.is_empty() {
        field(output, "Termos de busca", &detail.keywords.join(", "))?;
    }
    for (label, value) in [
        ("Resumo", Some(detail.summary.as_str())),
        ("Pergunta", detail.question.as_deref()),
        ("Resposta", detail.answer.as_deref()),
        ("Anotação", detail.body.as_deref()),
        ("Verificação", detail.verification.as_deref()),
    ] {
        if let Some(value) = value {
            writeln!(output, "\n**{label}**")?;
            block(output, value)?;
        }
    }
    for (id, snapshot) in snapshots(conn, &entry.id)? {
        write_evidence(output, &id, &snapshot)?;
    }
    Ok(())
}

fn write_evidence(output: &mut impl Write, id: &str, snapshot: &Snapshot) -> io::Result<()> {
    writeln!(output, "\n#### Evidência · {}\n", snapshot.purpose.as_str())?;
    field(output, "Referência", &format!("evidence:{id}"))?;
    let (version, run_id) = match &snapshot.origin {
        Origin::File {
            source_id,
            path,
            start_line,
            end_line,
            version,
            run_id,
        } => {
            field(output, "Fonte", source_id)?;
            field(
                output,
                "Arquivo",
                &format!("{path}:{start_line}–{end_line}"),
            )?;
            field(output, "SHA-256 do arquivo capturado", &snapshot.sha256)?;
            (version, run_id)
        }
        Origin::Pasted {
            origin,
            version,
            run_id,
        } => {
            field(output, "Origem da saída colada", origin)?;
            field(output, "SHA-256 da saída colada", &snapshot.sha256)?;
            (version, run_id)
        }
    };
    field(
        output,
        "Versão da evidência",
        version.as_deref().unwrap_or("desconhecida"),
    )?;
    if let Some(run_id) = run_id {
        field(output, "Execução", run_id)?;
    }
    writeln!(output, "\n**Recorte histórico**")?;
    block(output, &snapshot.excerpt)
}

fn field(output: &mut impl Write, label: &str, value: &str) -> io::Result<()> {
    let value = value.replace(['\r', '\n'], " ");
    let fence = backticks(&value, 1);
    writeln!(output, "- {label}: {fence} {value} {fence}")
}

fn block(output: &mut impl Write, value: &str) -> io::Result<()> {
    let fence = backticks(value, 3);
    write!(output, "\n{fence}\n{value}")?;
    if !value.ends_with('\n') {
        writeln!(output)?;
    }
    writeln!(output, "{fence}")
}

fn backticks(value: &str, minimum: usize) -> String {
    let longest = value
        .as_bytes()
        .split(|byte| *byte != b'`')
        .map(<[u8]>::len)
        .max()
        .unwrap_or(0);
    "`".repeat(minimum.max(longest + 1))
}
