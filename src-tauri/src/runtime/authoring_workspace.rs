//! Answers authoring requests for a project with a source folder. Nothing here writes to disk.

use std::cmp::Reverse;
use std::path::PathBuf;

use super::*;
use crate::persistence::blobs::sha256_hex;
use crate::persistence::store::PersistenceError;
use crate::runtime::file_diff;
use crate::runtime::registry::CommandContext;
use crate::runtime::workspace_files::FolderFiles;
use crate::sdk::{
    ProfileMatch, SourceWorkspaceAdapter, StagedFiles, StepRecord, WorkspaceFiles, WorkspaceResult,
};

const MAX_FILE_DIFF: usize = 64 * 1024;
const MAX_ALL_DIFFS: usize = 256 * 1024;

/// One file as it would be after every resource, with the hash of what is on disk now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct FileChange {
    pub path: String,
    pub created: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_sha256: Option<String>,
    pub sha256: String,
    pub size: usize,
    /// Missing for a file that isn't text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    /// Part of the diff was left out for length.
    pub truncated: bool,
}

#[derive(Debug, Serialize)]
struct FolderReconcileResponse {
    #[serde(flatten)]
    outcome: AuthoringReconcileResponse,
    file_changes: Vec<FileChange>,
}

/// A project's source folder and the adapters that may know its layout.
pub(super) struct Folder {
    root: PathBuf,
    adapters: Vec<Arc<dyn SourceWorkspaceAdapter>>,
}

type Known = (Arc<dyn SourceWorkspaceAdapter>, String);

impl Folder {
    pub fn of(registry: &SourceWorkspaceRegistry, project_id: &str) -> Option<Self> {
        let root = registry.workspace_root(project_id)?;
        let adapters = registry.adapters().to_vec();
        (!adapters.is_empty()).then_some(Self { root, adapters })
    }

    pub async fn capabilities(
        self,
        c: &CommandContext,
        r: ProjectRevParams,
    ) -> Result<Value, RuntimeError> {
        let rev = latest(c, &r.project_id, r.rev).await?;
        self.blocking(move |folder| {
            let files = FolderFiles::new(folder.root.clone());
            let (profile_id, capabilities, schemas) = match folder.recognise(&files) {
                Ok((adapter, id)) => (
                    Some(id),
                    adapter.capabilities(&files),
                    adapter.schemas(&files).map_err(validation_err)?,
                ),
                Err(_) => {
                    let first = folder.adapters.first();
                    let why = first.map(|a| a.capabilities(&files)).unwrap_or_default();
                    (None, why, Vec::new())
                }
            };
            to_json(&AuthoringCapabilitiesResponse {
                project_id: r.project_id,
                rev,
                profile_id,
                capabilities,
                schemas: schemas
                    .into_iter()
                    .map(|schema| SchemaAuthoringCapability {
                        fields: schema.fields.clone(),
                        ..schema.into()
                    })
                    .collect(),
                asset_constraints: asset_constraints(),
            })
        })
        .await
    }

    pub async fn script_verbs(
        self,
        c: &CommandContext,
        r: ProjectRevParams,
    ) -> Result<Value, RuntimeError> {
        let rev = latest(c, &r.project_id, r.rev).await?;
        self.blocking(move |folder| {
            let files = FolderFiles::new(folder.root.clone());
            let known = folder.recognise(&files).ok();
            to_json(&ScriptVerbsResponse {
                project_id: r.project_id,
                rev,
                verbs: known
                    .as_ref()
                    .map(|(a, _)| a.script_verbs(&files))
                    .unwrap_or_default(),
                profile_id: known.map(|(_, id)| id),
            })
        })
        .await
    }

    pub async fn reconcile(
        self,
        c: &CommandContext,
        project_id: String,
        mut bundle: AuthoringBundle,
        order: Vec<usize>,
    ) -> Result<Value, RuntimeError> {
        if bundle.mode == ReconcileMode::Propose {
            return Err(validation_err(vec![diag_error(
                "UNSUPPORTED_CAPABILITY",
                None,
                Some("/mode".into()),
                "Cartridge can't save changes to a source folder yet. It can check them and show each file's diff.",
                BTreeMap::from([("supported_modes".into(), "dry_run".into())]),
                "Use mode \"dry_run\" and give the person the diffs.",
            )]));
        }
        let rev = latest(c, &project_id, Some(bundle.expected_revision)).await?;
        self.blocking(move |folder| {
            let mut files = FolderFiles::new(folder.root.clone());
            let (adapter, _) = folder.recognise(&files).map_err(validation_err)?;
            for resource in &mut bundle.resources {
                let kind = resource.schema_id_mut();
                *kind = adapter.canonical_schema_id(kind).to_owned();
            }
            let mut run = Run::new(&*adapter, &mut files, &bundle);
            run.stage_all(order);
            let Run {
                resolved_order,
                resolved_refs,
                planned_operations,
                mut diagnostics,
                ..
            } = run;
            // Files from only some of the resources could look like the whole answer.
            let mut file_changes = Vec::new();
            if !has_errors(&diagnostics) {
                match changes(&files) {
                    Ok(changes) => {
                        let cut = changes.iter().filter(|c| c.truncated);
                        diagnostics.extend(cut.map(cut_short));
                        if changes.is_empty() {
                            diagnostics.push(nothing_to_change());
                        }
                        file_changes = changes;
                    }
                    Err(problems) => diagnostics.extend(problems),
                }
            }
            to_json(&FolderReconcileResponse {
                outcome: AuthoringReconcileResponse {
                    project_id,
                    rev,
                    mode: ReconcileMode::DryRun,
                    ok: !has_errors(&diagnostics),
                    resolved_order,
                    resolved_refs,
                    patch_count: file_changes.len(),
                    bytes_changed: planned_operations.iter().map(|op| op.bytes_changed).sum(),
                    planned_operations,
                    diagnostics,
                    proposal: None,
                },
                file_changes,
            })
        })
        .await
    }

    fn recognise(&self, files: &FolderFiles) -> WorkspaceResult<Known> {
        let mut reasons = Vec::new();
        for adapter in &self.adapters {
            match adapter.detect(files) {
                ProfileMatch::Matched { profile_id, .. } => {
                    return Ok((Arc::clone(adapter), profile_id));
                }
                ProfileMatch::DowngradedToLayer1 { reason } => reasons.push(reason),
            }
        }
        Err(vec![diag_error(
            "UNKNOWN_SOURCE_LAYOUT",
            None,
            None,
            format!(
                "Cartridge doesn't recognise this source folder: {}",
                reasons.join("; ")
            ),
            BTreeMap::new(),
            "Check that the right folder is connected and complete.",
        )])
    }

    async fn blocking<T: Send + 'static>(
        self,
        work: impl FnOnce(Self) -> Result<T, RuntimeError> + Send + 'static,
    ) -> Result<T, RuntimeError> {
        tokio::task::spawn_blocking(move || work(self))
            .await
            .map_err(|e| RuntimeError::Internal(e.to_string()))?
    }
}

/// A folder holds only the current files, so it can't answer for an earlier version.
async fn latest(c: &CommandContext, id: &str, asked: Option<i64>) -> Result<i64, RuntimeError> {
    let (_, observed, ..) = c.writer.read_project_revision(id, None).await?;
    match asked {
        Some(expected) if expected != observed => Err(RuntimeError::Persistence(
            PersistenceError::RevisionConflict { expected, observed },
        )),
        _ => Ok(observed),
    }
}

fn has_errors(diagnostics: &[AuthoringDiagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|d| d.severity == DiagnosticSeverity::Error)
}

fn is_delete(res: &AuthoringResource) -> bool {
    matches!(
        res,
        AuthoringResource::Entity {
            op: EntityOp::Delete,
            ..
        }
    )
}

/// Whether a value is a `$ref` or has one inside, such as in a tagged value.
fn holds_ref(given: &Value) -> bool {
    let mut found = Vec::new();
    collect_value_refs(given, "", "", &mut found, &mut Vec::new());
    !found.is_empty()
}

fn nothing_to_change() -> AuthoringDiagnostic {
    AuthoringDiagnostic {
        severity: DiagnosticSeverity::Info,
        ..diag_error(
            "NOTHING_TO_CHANGE",
            None,
            Some("/resources".into()),
            "The folder already has everything in this bundle.",
            BTreeMap::new(),
            "There is nothing to apply.",
        )
    }
}

fn cut_short(change: &FileChange) -> AuthoringDiagnostic {
    let mut note = diag_error(
        "DIFF_TRUNCATED",
        None,
        None,
        format!(
            "The diff of {} is too long to show in full, so some of its changes are missing.",
            change.path
        ),
        BTreeMap::from([("file".into(), change.path.clone())]),
        "Say the diff is cut short, and use smaller changes to see each one whole.",
    );
    note.severity = DiagnosticSeverity::Warning;
    note
}

fn changes(files: &FolderFiles) -> WorkspaceResult<Vec<FileChange>> {
    let mut left = MAX_ALL_DIFFS;
    let changed = files.changes()?;
    Ok(changed
        .into_iter()
        .map(|(path, old, new)| {
            let diff = file_diff::unified(path, old.as_deref(), new, left.min(MAX_FILE_DIFF));
            left = left.saturating_sub(diff.as_ref().map_or(0, |d| d.text.len()));
            FileChange {
                path: path.into(),
                created: old.is_none(),
                expected_sha256: old.as_deref().map(sha256_hex),
                sha256: sha256_hex(new),
                size: new.len(),
                truncated: diff.as_ref().is_some_and(|d| d.truncated),
                diff: diff.map(|d| d.text),
            }
        })
        .collect())
}

/// A record by schema and id, each in its one spelling.
type RecordKey = (String, String);

/// What earlier resources did to one record.
#[derive(Default)]
struct Touched {
    by: String,
    made: bool,
    deleted: bool,
    fields: BTreeMap<String, FieldValue>,
}

/// What one resource asked for, in the form later resources are compared with.
struct Wanted {
    op: &'static str,
    fields: BTreeMap<String, FieldValue>,
    staged: StagedFiles,
}

struct Run<'a> {
    adapter: &'a dyn SourceWorkspaceAdapter,
    files: &'a mut FolderFiles,
    bundle: &'a AuthoringBundle,
    touched: BTreeMap<RecordKey, Touched>,
    /// What the steps of each script here change.
    stepped: BTreeMap<String, Vec<StepRecord>>,
    failed: BTreeSet<String>,
    resolved_order: Vec<String>,
    resolved_refs: BTreeMap<String, String>,
    planned_operations: Vec<PlannedOperation>,
    diagnostics: Vec<AuthoringDiagnostic>,
}

impl<'a> Run<'a> {
    fn new(
        adapter: &'a dyn SourceWorkspaceAdapter,
        files: &'a mut FolderFiles,
        bundle: &'a AuthoringBundle,
    ) -> Self {
        Self {
            adapter,
            files,
            bundle,
            touched: BTreeMap::new(),
            stepped: BTreeMap::new(),
            failed: BTreeSet::new(),
            resolved_order: Vec::new(),
            resolved_refs: BTreeMap::new(),
            planned_operations: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    /// Deletes go last and from the end of each list, so every id still means what it did.
    fn stage_all(&mut self, order: Vec<usize>) {
        let bundle = self.bundle;
        let planned = order
            .into_iter()
            .filter_map(|i| Some((i, bundle.resources.get(i)?)));
        let (mut deletes, others): (Vec<_>, Vec<_>) = planned.partition(|(_, r)| is_delete(r));
        for (idx, res) in others {
            self.stage(idx, res);
        }
        deletes.sort_by_cached_key(|(idx, res)| {
            let id = match res {
                AuthoringResource::Entity { id, .. } => id,
                _ => &None,
            };
            let id = parse_entity_id(id, &self.resolved_refs, "", *idx, &mut Vec::new());
            Reverse(id.map(|id| {
                let (list, at) = place(id.as_str());
                (list.to_string(), at)
            }))
        });
        for (idx, res) in deletes {
            self.stage(idx, res);
        }
    }

    fn stage(&mut self, idx: usize, res: &AuthoringResource) {
        let name = res.resource_ref().to_string();
        self.resolved_order.push(name.clone());
        let needs = collect_resource_refs(res, idx, &mut Vec::new());
        // The resource it needs has already said why it failed.
        if needs.iter().any(|(target, _)| self.failed.contains(target)) {
            self.failed.insert(name);
            return;
        }
        let done = self
            .wanted(idx, res)
            .and_then(|wanted| self.keep(res, wanted));
        if let Err(problems) = done {
            self.diagnostics
                .extend(problems.into_iter().map(|mut problem| {
                    problem.resource_ref = Some(name.clone());
                    problem
                }));
            self.failed.insert(name);
        }
    }

    fn wanted(&mut self, idx: usize, res: &AuthoringResource) -> WorkspaceResult<Wanted> {
        match res {
            AuthoringResource::Asset {
                schema_id,
                id,
                spec,
                ..
            } => {
                let id = id.as_deref().map(EntityId::from);
                Ok(Wanted {
                    op: "asset",
                    fields: BTreeMap::new(),
                    staged: self
                        .adapter
                        .stage_asset(self.files, schema_id, id.as_ref(), spec)?,
                })
            }
            AuthoringResource::Script {
                schema_id,
                id,
                program,
                ..
            } => {
                let verbs = self.adapter.script_verbs(self.files);
                let links = step_links(program, &verbs);
                let mut wrong = check_step_links(&self.planned_operations, &links);
                wrong.extend(self.only_in_this_bundle(&links));
                if !wrong.is_empty() {
                    return Err(wrong);
                }
                let resolved = resolve_refs_in_value(program, &self.resolved_refs, false);
                let given = program;
                let program: ScriptProgram = serde_json::from_value(resolved).map_err(|e| {
                    vec![diag_error(
                        "INVALID_SCRIPT_PROGRAM",
                        None,
                        Some(format!("/resources/{idx}/program")),
                        format!("Invalid script program: {e}"),
                        BTreeMap::new(),
                        "Provide a valid ScriptProgram with entry and blocks.",
                    )]
                })?;
                let checks = validate_script_program(&program, &verbs);
                if has_errors(&checks) {
                    return Err(checks);
                }
                let id = id.as_deref().map(EntityId::from);
                let mut staged =
                    self.adapter
                        .stage_script(self.files, schema_id, id.as_ref(), &program)?;
                staged.diagnostics.extend(checks);
                let records =
                    self.adapter
                        .step_records(self.files, schema_id, id.as_ref(), &program)?;
                let wrong = self.numbered_in_this_bundle(given, &records);
                if !wrong.is_empty() {
                    return Err(wrong);
                }
                self.stepped.insert(res.resource_ref().into(), records);
                Ok(Wanted {
                    op: "script",
                    fields: BTreeMap::new(),
                    staged,
                })
            }
            AuthoringResource::Entity {
                op,
                schema_id,
                id: given,
                match_key,
                fields: given_fields,
                ..
            } => {
                let mut problems = Vec::new();
                let refs = &self.resolved_refs;
                let at = |part| format!("/resources/{idx}/{part}");
                let id = parse_entity_id(given, refs, "", idx, &mut problems);
                let key = parse_field_map(match_key, refs, "", &at("match_key"), &mut problems);
                let fields = parse_field_map(given_fields, refs, "", &at("fields"), &mut problems);
                if !problems.is_empty() {
                    return Err(problems);
                }
                let key_id = match_key.get("id");
                check_ref_kinds(
                    &self.planned_operations,
                    (given.as_ref(), key_id),
                    schema_id,
                )
                .map_err(|problem| vec![*problem])?;
                self.check_links(
                    schema_id,
                    [("match_key", match_key), ("fields", given_fields)],
                )?;
                let by_ref = [given.as_ref(), key_id]
                    .into_iter()
                    .flatten()
                    .any(holds_ref);
                if let Some(id) = id.as_ref().filter(|_| !by_ref) {
                    self.was_there(schema_id, id)?;
                }
                let (key, mut fields) = (self.one_spelling(key)?, self.one_spelling(fields)?);
                let schema_id = schema_id.clone();
                let (op, mutation) = match (op, id) {
                    (EntityOp::Create, id) => {
                        let fields = fields.clone();
                        (
                            "create",
                            AuthoringMutation::Create {
                                schema_id,
                                id,
                                fields,
                            },
                        )
                    }
                    (EntityOp::Update, Some(id)) => {
                        let changes = fields.clone();
                        (
                            "update",
                            AuthoringMutation::Update {
                                schema_id,
                                id,
                                changes,
                            },
                        )
                    }
                    (EntityOp::Delete, Some(id)) => {
                        ("delete", AuthoringMutation::Delete { schema_id, id })
                    }
                    (EntityOp::Upsert, id) => {
                        self.upsert(schema_id, id, by_ref, key, fields.clone())?
                    }
                    // `plan_bundle` refuses a change or a delete with no id.
                    (EntityOp::Update | EntityOp::Delete, None) => return Err(Vec::new()),
                };
                let staged = match &mutation {
                    AuthoringMutation::Update { id, changes, .. } if changes.is_empty() => {
                        StagedFiles {
                            resolved_id: id.0.clone(),
                            ..StagedFiles::default()
                        }
                    }
                    AuthoringMutation::Delete { schema_id, id } => {
                        let key = (schema_id.clone(), id.0.clone());
                        let clashes = self.clashes(&key, op, &fields);
                        if !clashes.is_empty() {
                            return Err(clashes);
                        }
                        let used = self.used_in_steps(&key, res.resource_ref());
                        if !used.is_empty() {
                            return Err(used);
                        }
                        self.adapter.stage_file_patches(self.files, &mutation)?
                    }
                    _ => self.adapter.stage_file_patches(self.files, &mutation)?,
                };
                if let AuthoringMutation::Create { fields: all, .. } = mutation {
                    fields = all;
                }
                Ok(Wanted { op, fields, staged })
            }
        }
    }

    /// Refuses a `$ref` in a field that links to another kind, as its id could mean something there.
    fn check_links(
        &self,
        schema_id: &str,
        given: [(&str, &BTreeMap<String, Value>); 2],
    ) -> WorkspaceResult<()> {
        let mut refs = Vec::new();
        for (part, fields) in given {
            for (name, value) in fields {
                let mut found = Vec::new();
                let at = format!("/{part}/{name}");
                collect_value_refs(value, &at, "", &mut found, &mut Vec::new());
                refs.extend(found.into_iter().map(|(target, at)| (name, target, at)));
            }
        }
        if refs.is_empty() {
            return Ok(());
        }
        let schemas = self.adapter.schemas(self.files)?;
        let schema = schemas.iter().find(|s| s.id == schema_id);
        let mut problems = Vec::new();
        for (name, target, at) in refs {
            // A key's id is that of the record itself.
            let own_id = name == "id" && at.starts_with("/match_key/");
            let name = self.adapter.canonical_field_name(name);
            let field = schema.and_then(|s| s.fields.iter().find(|f| f.name == name));
            let link = field.and_then(|field| match &field.field_type {
                FieldType::EntityRef { target_schema } => Some(target_schema),
                _ => field.display.link_schema.as_ref(),
            });
            let link = link.map(String::as_str).or(own_id.then_some(schema_id));
            let checked =
                link.map(|link| check_ref_kind(&self.planned_operations, &target, link, &at));
            problems.extend(checked.and_then(Result::err).map(|problem| *problem));
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems)
        }
    }

    /// Refuses an id that only exists because of the bundle, which has to use the `$ref`.
    fn was_there(&self, schema_id: &str, id: &EntityId) -> WorkspaceResult<()> {
        let same = self.touched.get(&(schema_id.to_string(), id.0.clone()));
        if same.is_some_and(|was| was.made) {
            let before = self.files.before();
            self.adapter.read_entity(&before, schema_id, id)?;
        }
        Ok(())
    }

    fn only_in_this_bundle(&self, links: &[StepLink<'_>]) -> Vec<AuthoringDiagnostic> {
        let mut problems = Vec::new();
        for link in links {
            let id = link.given.as_str().map(EntityId::from);
            let there = id.map(|id| self.was_there(link.target_schema, &id));
            for mut problem in there.and_then(Result::err).unwrap_or_default() {
                problem.field_path = Some(link.at.clone());
                problem.suggested_fix = Some("Use the $ref of the resource that adds it.".into());
                problems.push(problem);
            }
        }
        problems
    }

    /// Refuses a number for a record only the bundle adds, which nothing says is the one meant.
    fn numbered_in_this_bundle(
        &self,
        program: &Value,
        records: &[StepRecord],
    ) -> Vec<AuthoringDiagnostic> {
        let mut problems = Vec::new();
        for record in records.iter().filter(|record| !record.by_name) {
            let Some(given) = program.pointer(&record.at).and_then(Value::as_str) else {
                continue;
            };
            let there = self.was_there(&record.schema_id, &record.id);
            for mut problem in there.err().unwrap_or_default() {
                problem.field_path = Some(record.at.clone());
                problem.message = format!("{given:?} names nobody until this bundle is applied.");
                problem.suggested_fix = Some("Use the $ref of the resource that adds it.".into());
                problems.push(problem);
            }
        }
        problems
    }

    /// Refuses to delete what a script in the same bundle changes, whichever comes first.
    fn used_in_steps(&self, (schema_id, id): &RecordKey, by: &str) -> Vec<AuthoringDiagnostic> {
        let mut problems = Vec::new();
        for (script, records) in &self.stepped {
            let mut same = records.iter();
            let same = same.find(|record| record.schema_id == *schema_id && record.id.0 == *id);
            problems.extend(same.map(|record| {
                diag_error(
                    "ENTITY_DELETED_IN_BUNDLE",
                    None,
                    Some("/id".into()),
                    format!("'{by}' deletes {id}, but a step of '{script}' uses it."),
                    BTreeMap::from([
                        ("id".into(), id.clone()),
                        ("used_by".into(), script.clone()),
                        ("used_at".into(), record.at.clone()),
                    ]),
                    format!("Remove '{by}', or take that step out of '{script}'."),
                )
            }));
        }
        problems
    }

    /// Refuses one field given twice under two names.
    fn one_spelling(
        &self,
        fields: BTreeMap<String, FieldValue>,
    ) -> WorkspaceResult<BTreeMap<String, FieldValue>> {
        let mut out = BTreeMap::new();
        for (name, value) in fields {
            let canonical = self.adapter.canonical_field_name(&name).to_string();
            let text = plain(&value);
            let other = out.insert(canonical.clone(), value);
            if other.is_some_and(|other| plain(&other) != text) {
                return Err(vec![diag_error(
                    "CONFLICTING_FIELDS",
                    None,
                    Some(format!("/fields/{name}")),
                    format!("{name} is another name for {canonical}, and the two differ."),
                    BTreeMap::new(),
                    format!("Give only {canonical}."),
                )]);
            }
        }
        Ok(out)
    }

    /// A key means the records as they were before the bundle, unless it names one by `$ref`.
    fn upsert(
        &self,
        schema_id: String,
        id: Option<EntityId>,
        by_ref: bool,
        mut key: BTreeMap<String, FieldValue>,
        fields: BTreeMap<String, FieldValue>,
    ) -> WorkspaceResult<(&'static str, AuthoringMutation)> {
        let files: &dyn WorkspaceFiles = self.files;
        let schemas = self.adapter.schemas(files)?;
        let schema = schemas.iter().find(|s| s.id == schema_id);
        let unknown: Vec<_> = key
            .keys()
            .filter(|name| {
                *name != "id" && !schema.is_some_and(|s| s.fields.iter().any(|f| f.name == **name))
            })
            .map(|name| {
                diag_error(
                    "UNKNOWN_FIELD",
                    None,
                    Some(format!("/match_key/{name}")),
                    format!("Records in {schema_id} have no {name}, so none can be found by it."),
                    BTreeMap::new(),
                    "Use fields that authoring_capabilities or an existing record shows.",
                )
            })
            .collect();
        if schema.is_some() && !unknown.is_empty() {
            return Err(unknown);
        }
        let by_id = key.remove("id").as_ref().map(plain).map(EntityId);
        let id = by_id.or(id);
        let find = |files: &dyn WorkspaceFiles| -> WorkspaceResult<Vec<EntityId>> {
            let mut found: Vec<EntityId> = if key.is_empty() {
                let all = self.adapter.list_entities(files, &schema_id)?.into_iter();
                all.map(|summary| summary.id).collect()
            } else {
                let same = |fields: &BTreeMap<String, FieldValue>| {
                    key.iter().all(|(name, want)| {
                        fields.get(name).is_some_and(|v| plain(v) == plain(want))
                    })
                };
                let all = self.adapter.read_entities(files, &schema_id)?.into_iter();
                all.filter(|record| same(&record.fields))
                    .map(|record| record.id)
                    .collect()
            };
            found.retain(|one| id.as_ref().is_none_or(|id| id == one));
            Ok(found)
        };
        let changed = self.touched.keys().any(|(schema, _)| *schema == schema_id);
        let mut found = if changed && !by_ref {
            let found = find(&self.files.before())?;
            if found.is_empty() && !find(files)?.is_empty() {
                return Err(vec![key_fits_only_this_bundle()]);
            }
            found
        } else {
            find(files)?
        };
        if found.len() > 1 {
            let shown: Vec<_> = found.iter().take(5).map(EntityId::as_str).collect();
            return Err(vec![diag_error(
                "AMBIGUOUS_MATCH",
                None,
                Some("/match_key".into()),
                format!(
                    "{} records match, such as {}.",
                    found.len(),
                    shown.join(", ")
                ),
                BTreeMap::from([("matches".into(), found.len().to_string())]),
                "Add a field that only one of them has, or use op \"update\" with its id.",
            )]);
        }
        Ok(match found.pop() {
            Some(id) => {
                // Asking again for what is already there changes nothing.
                let now = self.adapter.read_entity(files, &schema_id, &id)?.fields;
                let mut changes = fields;
                changes.retain(|name, want| {
                    now.get(name).is_none_or(|have| plain(have) != plain(want))
                });
                (
                    "update",
                    AuthoringMutation::Update {
                        schema_id,
                        id,
                        changes,
                    },
                )
            }
            None => {
                key.extend(fields);
                (
                    "create",
                    AuthoringMutation::Create {
                        schema_id,
                        id,
                        fields: key,
                    },
                )
            }
        })
    }

    /// Adds one resource's files, unless they undo what an earlier resource asked for.
    fn keep(&mut self, res: &AuthoringResource, wanted: Wanted) -> WorkspaceResult<()> {
        let Wanted { op, fields, staged } = wanted;
        if has_errors(&staged.diagnostics) {
            return Err(staged.diagnostics);
        }
        let key = (res.schema_id().to_string(), staged.resolved_id.clone());
        // A delete was compared before it was staged, while its id still meant the same record.
        if op != "delete" {
            let clashes = self.clashes(&key, op, &fields);
            if !clashes.is_empty() {
                return Err(clashes);
            }
        }
        let mut bytes_changed = 0_usize;
        for patch in &staged.patches {
            let before = self.files.read(&patch.rel_path)?.unwrap_or_default();
            bytes_changed = bytes_changed.saturating_add(changed_len(&before, &patch.content));
        }
        let patch_count = staged.patches.len();
        self.files.stage(staged.patches)?;

        let name = res.resource_ref().to_string();
        let touched = self.touched.entry(key).or_default();
        touched.by.clone_from(&name);
        touched.made |= matches!(op, "create" | "asset" | "script");
        touched.deleted |= op == "delete";
        touched.fields.extend(fields);
        self.diagnostics
            .extend(staged.diagnostics.into_iter().map(|mut note| {
                note.resource_ref = Some(name.clone());
                note
            }));
        self.resolved_refs
            .insert(name.clone(), staged.resolved_id.clone());
        self.planned_operations.push(PlannedOperation {
            resource_ref: name,
            kind: res.kind_name().into(),
            schema_id: res.schema_id().into(),
            resolved_op: op.into(),
            resolved_id: staged.resolved_id.clone(),
            patch_count,
            bytes_changed,
        });
        if op == "delete" {
            self.follow_delete(res.schema_id(), &staged.resolved_id);
        }
        Ok(())
    }

    /// Ids of records the bundle made or changed are reported as they are at the end.
    fn follow_delete(&mut self, schema_id: &str, deleted: &str) {
        let (list, Some(gone)) = place(deleted) else {
            return;
        };
        for planned in &mut self.planned_operations {
            let (its_list, at) = place(&planned.resolved_id);
            let is_after = at.is_some_and(|at| at > gone) && its_list == list;
            if !is_after || planned.schema_id != schema_id || planned.resolved_op == "delete" {
                continue;
            }
            let now = at.unwrap_or_default().saturating_sub(1);
            planned.resolved_id = format!("{list}:{now}");
            self.resolved_refs
                .insert(planned.resource_ref.clone(), planned.resolved_id.clone());
        }
    }

    fn clashes(
        &self,
        key: &RecordKey,
        op: &str,
        fields: &BTreeMap<String, FieldValue>,
    ) -> Vec<AuthoringDiagnostic> {
        let clash = |by: &str, path: Option<String>, message: String| {
            diag_error(
                "CONFLICTING_CHANGE",
                None,
                path,
                message,
                BTreeMap::from([("conflicts_with".into(), by.into())]),
                "Ask for each change once.",
            )
        };
        let (_, id) = key;
        let Some(was) = self.touched.get(key) else {
            return Vec::new();
        };
        if op != "update" || was.deleted {
            return vec![clash(
                &was.by,
                None,
                format!("'{}' already changes {id}.", was.by),
            )];
        }
        let differs = |(name, new): (&String, &FieldValue)| {
            let old = was
                .fields
                .get(name)
                .filter(|old| plain(old) != plain(new))?;
            let message = format!(
                "'{}' already sets {name} of {id} to {}.",
                was.by,
                plain(old)
            );
            Some(clash(&was.by, Some(format!("/fields/{name}")), message))
        };
        fields.iter().filter_map(differs).collect()
    }
}

/// An id's list and its number in that list, when it ends in one.
fn place(id: &str) -> (&str, Option<u64>) {
    match id.rsplit_once(':') {
        Some((list, n)) if n.parse::<u64>().is_ok() => (list, n.parse().ok()),
        _ => (id, None),
    }
}

/// Source files write 3 and "3" for the same value.
fn plain(value: &FieldValue) -> String {
    match value {
        FieldValue::Text(s) | FieldValue::Enum(s) | FieldValue::EntityRef(s) => s.clone(),
        other => match serde_json::to_value(other)
            .ok()
            .and_then(|v| v.get("value").cloned())
        {
            Some(value) => value.to_string(),
            None => format!("{other:?}"),
        },
    }
}

/// The length of the part that isn't the same at both ends.
fn changed_len(before: &[u8], after: &[u8]) -> usize {
    let start = before.iter().zip(after).take_while(|(a, b)| a == b).count();
    let shorter = before.len().min(after.len()) - start;
    let same = before
        .iter()
        .rev()
        .zip(after.iter().rev())
        .take_while(|(a, b)| a == b);
    before.len().max(after.len()) - start - same.count().min(shorter)
}

#[cfg(test)]
#[path = "authoring_workspace_tests.rs"]
mod tests;
