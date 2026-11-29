use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::Serialize;

use crate::{
    config::Catalog,
    error::Result,
    export,
    memory::record,
    model::{EventKind, EvidenceInput, Purpose, RecordRequest},
    storage::{Storage, private_dir},
};

#[derive(Serialize)]
pub struct DemoOutput {
    catalog: PathBuf,
    project_id: &'static str,
    investigation_id: String,
    markdown: PathBuf,
}

pub fn create(destination: &Path) -> Result<DemoOutput> {
    private_dir(destination, false)?;
    let files = [
        (
            "catalog.toml",
            include_str!("../examples/demo/catalog.toml"),
        ),
        (
            "projects/pw-fixture.toml",
            include_str!("../examples/demo/pw-fixture.toml"),
        ),
        (
            "projects/geral.toml",
            include_str!("../examples/demo/geral.toml"),
        ),
        (
            "projects/pw-utilitarios.toml",
            include_str!("../examples/demo/pw-utilitarios.toml"),
        ),
        (
            "pw-src/EnviarMoedas.ps1",
            include_str!("../examples/demo/pw-src/EnviarMoedas.ps1"),
        ),
        (
            "guides/operacao.md",
            include_str!("../examples/demo/guides/operacao.md"),
        ),
        (
            "chosen-runs/simulacao-002.log",
            include_str!("../examples/demo/chosen-runs/simulacao-002.log"),
        ),
        (
            "shared-guides/padroes-de-codigo.md",
            include_str!("../examples/demo/shared-guides/padroes-de-codigo.md"),
        ),
        (
            "utility-guides/diagnostico-de-logs.md",
            include_str!("../examples/demo/utility-guides/diagnostico-de-logs.md"),
        ),
    ];
    for (file, data) in files {
        let path = destination.join(file);
        if let Some(parent) = path.parent() {
            private_dir(parent, true)?;
        }
        fs::write(path, data)?;
    }

    let config = fs::canonicalize(destination.join("catalog.toml"))?;
    let catalog = Catalog::load(&config)?;
    let storage = Storage::initialize(&catalog.storage)?;
    let project = catalog.project("pw-fixture")?;
    let mut conn = storage.connect()?;

    let mut symptom = entry(
        "demo-symptom",
        EventKind::Symptom,
        "EnviarMoedas.ps1 falhou com PW-MOEDA-042: destinatário ausente.",
    );
    symptom.question = Some("Já tivemos o erro PW-MOEDA-042 no EnviarMoedas.ps1?".into());
    let investigation = record(&mut conn, project, symptom)?.investigation_id;

    let mut attempt = entry(
        "demo-attempt",
        EventKind::Attempt,
        "Aumentar o timeout foi descartado. PW-MOEDA-042 ocorreu antes da etapa de envio na simulação.",
    );
    attempt.investigation_id = Some(investigation.clone());
    record(&mut conn, project, attempt)?;

    let cause = EvidenceInput::File {
        purpose: Purpose::Cause,
        source_id: "scripts".into(),
        path: "EnviarMoedas.ps1".into(),
        start_line: 4,
        end_line: Some(6),
        run_id: None,
    };
    let mut diagnosis = entry(
        "demo-diagnosis",
        EventKind::Diagnosis,
        "PW-MOEDA-042 era disparado porque RecipientId chegava vazio ao EnviarMoedas.ps1.",
    );
    diagnosis.investigation_id = Some(investigation.clone());
    diagnosis.evidence.push(cause);
    record(&mut conn, project, diagnosis)?;

    let mut fix = entry(
        "demo-fix",
        EventKind::VerifiedFix,
        "PW-MOEDA-042 no EnviarMoedas.ps1 foi resolvido na simulação ao preencher RecipientId.",
    );
    fix.investigation_id = Some(investigation.clone());
    fix.answer =
        Some("Passar RecipientId não vazio à chamada do script na versão fictícia.".into());
    fix.verification = Some("A execução fictícia simulacao-002 aceitou o identificador fornecido e não emitiu PW-MOEDA-042. Nenhuma moeda foi movimentada.".into());
    fix.evidence = vec![
        EvidenceInput::File {
            purpose: Purpose::Cause,
            source_id: "scripts".into(),
            path: "EnviarMoedas.ps1".into(),
            start_line: 4,
            end_line: Some(6),
            run_id: None,
        },
        EvidenceInput::File {
            purpose: Purpose::Verification,
            source_id: "execucoes".into(),
            path: "simulacao-002.log".into(),
            start_line: 2,
            end_line: Some(4),
            run_id: Some("simulacao-002".into()),
        },
    ];
    record(&mut conn, project, fix)?;

    let markdown = config.with_file_name("investigacao.md");
    let mut output = fs::File::create_new(&markdown)?;
    let view = conn.transaction()?;
    export::investigation(&view, project, &investigation, &mut output)?;
    Ok(DemoOutput {
        catalog: config,
        project_id: "pw-fixture",
        investigation_id: investigation,
        markdown,
    })
}

fn entry(key: &str, kind: EventKind, summary: &str) -> RecordRequest {
    RecordRequest {
        project_id: "pw-fixture".into(),
        idempotency_key: key.into(),
        investigation_id: None,
        supersedes: None,
        kind,
        summary: summary.into(),
        question: None,
        answer: None,
        keywords: vec![
            "PW-MOEDA-042".into(),
            "EnviarMoedas.ps1".into(),
            "RecipientId".into(),
        ],
        version: Some("fixture-v1".into()),
        verification: None,
        evidence: Vec::new(),
    }
}
