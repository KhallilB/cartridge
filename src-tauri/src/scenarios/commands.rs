use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::Deserialize;
use serde_json::json;

use crate::emulator::service::ServiceError;
use crate::emulator::MgbaCore;
use crate::persistence::store::PersistenceError;
use crate::runtime::registry::{add, parse, to_json, CommandRegistry, RiskLevel, RuntimeError};
use crate::scenarios::runner::run_scenario;
use crate::scenarios::spec::{parse_scenario, ScenarioReport};

const MAX_STORED_REPORTS: usize = 64;

#[derive(Default)]
struct ReportStore {
    next_id: u64,
    reports: BTreeMap<String, ScenarioReport>,
}

impl ReportStore {
    fn insert(&mut self, mut report: ScenarioReport) -> ScenarioReport {
        self.next_id = self.next_id.saturating_add(1);
        let run_id = format!("scn-{:06}", self.next_id);
        report.run_id = run_id.clone();
        if self.reports.len() >= MAX_STORED_REPORTS {
            let _ = self.reports.pop_first();
        }
        self.reports.insert(run_id, report.clone());
        report
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenarioRunParams {
    project_id: String,
    spec: String,
    #[serde(default)]
    rev: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenarioResultParams {
    run_id: String,
}

struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub fn register_scenario_commands(reg: &mut CommandRegistry) -> Result<(), RuntimeError> {
    let store = Arc::new(Mutex::new(ReportStore::default()));
    let run_store = Arc::clone(&store);
    add(
        reg,
        "scenario_run",
        "Run a declarative YAML/JSON scenario in an isolated libmgba session and save sandbox",
        RiskLevel::Control,
        json!({
            "type": "object", "additionalProperties": false, "required": ["project_id", "spec"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "spec": {"type": "string", "minLength": 1},
                "rev": {"type": "integer", "minimum": 0}
            }
        }),
        move |p, c| {
            let store = Arc::clone(&run_store);
            async move {
                let r: ScenarioRunParams = parse(p)?;
                if r.project_id.trim().is_empty() {
                    return Err(RuntimeError::InvalidParams("project_id is empty".into()));
                }
                let spec = parse_scenario(&r.spec)
                    .map_err(|e| RuntimeError::InvalidParams(e.to_string()))?;
                let (rev, rom_bytes) = c.writer.read_revision_blob(&r.project_id, r.rev).await?;
                let sha = c
                    .writer
                    .list_revisions(&r.project_id)
                    .await?
                    .into_iter()
                    .find(|row| row.rev == rev)
                    .map(|row| row.blob_sha256)
                    .ok_or_else(|| RuntimeError::Internal(format!("revision {rev} disappeared")))?;
                let cancel = Arc::new(AtomicBool::new(false));
                let _cancel_guard = CancelOnDrop(Arc::clone(&cancel));
                let report = tokio::task::spawn_blocking(move || {
                    let mut core = MgbaCore::new(0)?;
                    run_scenario(&mut core, &rom_bytes, sha, &spec, Some(&cancel))
                })
                .await
                .map_err(|e| RuntimeError::Internal(format!("scenario worker failed: {e}")))?
                .map_err(|e| RuntimeError::Emulator(ServiceError::Core(e)))?;
                let saved = store
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(report);
                to_json(&saved)
            }
        },
    )?;

    add(
        reg,
        "scenario_result",
        "Fetch a stored scenario report by run_id",
        RiskLevel::ReadOnly,
        json!({"type": "object", "additionalProperties": false, "required": ["run_id"], "properties": {
            "run_id": {"type": "string", "minLength": 1}
        }}),
        move |p, _| {
            let store = Arc::clone(&store);
            async move {
                let r: ScenarioResultParams = parse(p)?;
                if r.run_id.trim().is_empty() {
                    return Err(RuntimeError::InvalidParams("run_id is empty".into()));
                }
                let report = store
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .reports
                    .get(&r.run_id)
                    .cloned()
                    .ok_or(RuntimeError::Persistence(PersistenceError::NotFound))?;
                to_json(&report)
            }
        },
    )
}
