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
    note_reference_id: String,
}

pub fn create(destination: &Path) -> Result<DemoOutput> {
    private_dir(destination, false)?;
    let files = [
        (
            "catalog.toml",
            include_str!("../examples/demo/catalog.toml"),
        ),
        (
            "projects/sample-app.toml",
            include_str!("../examples/demo/sample-app.toml"),
        ),
        (
            "projects/geral.toml",
            include_str!("../examples/demo/geral.toml"),
        ),
        (
            "projects/tools.toml",
            include_str!("../examples/demo/tools.toml"),
        ),
        (
            "app-src/validate-config.ps1",
            include_str!("../examples/demo/app-src/validate-config.ps1"),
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
    let project = catalog.project("sample-app")?;
    let mut conn = storage.connect()?;

    let mut symptom = entry(
        "demo-symptom",
        EventKind::Symptom,
        "validate-config.ps1 falhou com CONFIG-001: caminho de configuração ausente.",
    );
    symptom.question = Some("Já tivemos o erro CONFIG-001 no validate-config.ps1?".into());
    let investigation = record(&mut conn, project, symptom)?.investigation_id;

    let mut attempt = entry(
        "demo-attempt",
        EventKind::Attempt,
        "Aumentar o timeout foi descartado. CONFIG-001 ocorreu na validação da entrada.",
    );
    attempt.investigation_id = Some(investigation.clone());
    record(&mut conn, project, attempt)?;

    let cause = EvidenceInput::File {
        purpose: Purpose::Cause,
        source_id: "scripts".into(),
        path: "validate-config.ps1".into(),
        start_line: 4,
        end_line: Some(6),
        run_id: None,
    };
    let mut diagnosis = entry(
        "demo-diagnosis",
        EventKind::Diagnosis,
        "CONFIG-001 era disparado porque ConfigPath estava vazio ao chamar validate-config.ps1.",
    );
    diagnosis.investigation_id = Some(investigation.clone());
    diagnosis.evidence.push(cause);
    record(&mut conn, project, diagnosis)?;

    let mut fix = entry(
        "demo-fix",
        EventKind::VerifiedFix,
        "CONFIG-001 no validate-config.ps1 foi resolvido na simulação ao fornecer ConfigPath.",
    );
    fix.investigation_id = Some(investigation.clone());
    fix.answer = Some("Passar um caminho de configuração não vazio ao script.".into());
    fix.verification = Some(
        "A execução simulacao-002 aceitou o caminho fornecido e concluiu sem CONFIG-001.".into(),
    );
    fix.evidence = vec![
        EvidenceInput::File {
            purpose: Purpose::Cause,
            source_id: "scripts".into(),
            path: "validate-config.ps1".into(),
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

    let mut note = entry(
        "demo-note",
        EventKind::Note,
        "Como retomar a configuração local",
    );
    note.keywords.clear();
    note.version = None;
    note.body = Some(
        "- Confira o caminho do catálogo.\n- Próximo passo: validar a configuração em outro ambiente."
            .into(),
    );
    let note_reference_id = record(&mut conn, project, note)?.reference_id;

    let markdown = config.with_file_name("investigacao.md");
    let mut output = fs::File::create_new(&markdown)?;
    let view = conn.transaction()?;
    export::investigation(&view, project, &investigation, &mut output)?;
    Ok(DemoOutput {
        catalog: config,
        project_id: "sample-app",
        investigation_id: investigation,
        markdown,
        note_reference_id,
    })
}

fn entry(key: &str, kind: EventKind, summary: &str) -> RecordRequest {
    RecordRequest {
        project_id: "sample-app".into(),
        idempotency_key: key.into(),
        investigation_id: None,
        supersedes: None,
        kind,
        summary: summary.into(),
        question: None,
        answer: None,
        keywords: vec![
            "CONFIG-001".into(),
            "validate-config.ps1".into(),
            "ConfigPath".into(),
        ],
        version: Some("fixture-v1".into()),
        verification: None,
        evidence: Vec::new(),
        body: None,
    }
}
