//! Bundles for a made-up game whose ids are places in a list, sent through the real command.

use super::*;
use crate::runtime::authoring::AuthoringReconcileResponse;
use crate::sdk::ListFieldSpec;

/// Each list is a count, then three bytes a record: glow, shade and a note no record shows.
const LISTS: [(&str, usize); 2] = [("lamps", 0x200), ("bells", 0x240)];
const SCRIPT_AT: usize = 0x300;
const ROOM: usize = 8;
const FIELDS: [&str; 3] = ["glow", "shade", "note"];
/// Lamps 1 and 3 have the same shade.
const LAMPS: [[u8; 3]; 4] = [[10, 1, 0], [20, 2, 0], [30, 3, 0], [40, 2, 0]];
const BELLS: [[u8; 3]; 2] = [[60, 6, 0], [70, 7, 0]];

struct ListGame(Vec<EntitySchema>);

fn at(schema_id: &str) -> Result<usize, AdapterError> {
    let mut lists = LISTS.iter();
    let found = lists.find(|(id, _)| *id == schema_id);
    found
        .map(|(_, at)| *at)
        .ok_or_else(|| AdapterError::UnknownSchema(schema_id.into()))
}

fn held(rom: &[u8], at: usize) -> Vec<[u8; 3]> {
    let count = usize::from(rom[at]);
    rom[at + 1..].as_chunks().0[..count].to_vec()
}

fn written(list: &[[u8; 3]]) -> Vec<u8> {
    let mut bytes = vec![list.len() as u8];
    bytes.extend(list.iter().flatten());
    bytes.resize(1 + ROOM * 3, 0);
    bytes
}

fn place(schema_id: &str, id: &EntityId, count: usize) -> Result<usize, AdapterError> {
    let place = id.as_str().parse().ok().filter(|at| *at < count);
    place.ok_or_else(|| AdapterError::UnknownEntity {
        schema_id: schema_id.into(),
        id: id.clone(),
    })
}

fn game() -> Vec<u8> {
    let mut rom = build_homebrew_rom();
    rom.resize(1024, 0);
    for ((_, at), list) in LISTS.into_iter().zip([&LAMPS[..], &BELLS[..]]) {
        let bytes = written(list);
        rom[at..at + bytes.len()].copy_from_slice(&bytes);
    }
    rom
}

impl ListGame {
    fn new() -> Self {
        let field = |name: &str| FieldDescriptor {
            name: name.into(),
            label: name.into(),
            field_type: FieldType::U8,
            constraints: FieldConstraints::default(),
            display: FieldDisplay::default(),
        };
        let schema = |(id, _): (&str, usize)| EntitySchema {
            id: id.into(),
            label: id.into(),
            fields: FIELDS.map(field).to_vec(),
            operations: vec![
                SchemaOperation::Read,
                SchemaOperation::Update,
                SchemaOperation::Create,
                SchemaOperation::Delete,
            ],
            creation_template: None,
            members: None,
        };
        Self(LISTS.map(schema).to_vec())
    }
}

impl GameAdapter for ListGame {
    fn match_rom(&self, _: &RomHeader, _: &[u8]) -> ProfileMatch {
        let kinds = [
            CapabilityKind::EntityRead,
            CapabilityKind::EntityEdit,
            CapabilityKind::EntityCreate,
            CapabilityKind::EntityDelete,
            CapabilityKind::ScriptEdit,
        ];
        ProfileMatch::Matched {
            profile_id: "lists".into(),
            title: "Lists".into(),
            capabilities: kinds
                .map(|kind| CapabilityDescriptor {
                    kind,
                    available: true,
                    reason: None,
                })
                .to_vec(),
        }
    }

    fn schemas(&self) -> &[EntitySchema] {
        &self.0
    }

    fn list_entities(
        &self,
        rom: &[u8],
        schema_id: &str,
    ) -> Result<Vec<EntitySummary>, AdapterError> {
        let ids = 0..held(rom, at(schema_id)?).len();
        let summary = |nth: usize| EntitySummary {
            id: nth.to_string().into(),
            label: nth.to_string(),
        };
        Ok(ids.map(summary).collect())
    }

    fn read_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
        let list = held(rom, at(schema_id)?);
        let record = list[place(schema_id, id, list.len())?];
        let shown = FIELDS.into_iter().zip(record).take(2);
        Ok(EntityRecord {
            schema_id: schema_id.into(),
            id: id.clone(),
            fields: shown
                .map(|(name, value)| (name.into(), FieldValue::U8(value)))
                .collect(),
        })
    }

    fn stage_edit(&self, _: &[u8], _: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        Ok(Vec::new())
    }

    fn validate_mutation(
        &self,
        _: &[u8],
        _: &AuthoringMutation,
        _: Option<BaseProvenance<'_>>,
    ) -> Result<Vec<AuthoringDiagnostic>, AdapterError> {
        Ok(Vec::new())
    }

    /// Writes only the bytes that change, as the real adapters do.
    fn stage_authoring_mutation(
        &self,
        rom: &[u8],
        mutation: &AuthoringMutation,
        _: Option<BaseProvenance<'_>>,
    ) -> Result<StagedAuthoring, AdapterError> {
        let schema_id = mutation.schema_id();
        let at = at(schema_id)?;
        let mut list = held(rom, at);
        let set = |record: &mut [u8; 3], fields: &BTreeMap<String, FieldValue>| {
            for (name, byte) in FIELDS.iter().zip(record) {
                if let Some(FieldValue::U8(value)) = fields.get(*name) {
                    *byte = *value;
                }
            }
        };
        let nth = match mutation {
            AuthoringMutation::Create { fields, .. } => {
                let mut new = [0; 3];
                set(&mut new, fields);
                list.push(new);
                list.len() - 1
            }
            AuthoringMutation::Update { id, changes, .. } => {
                let nth = place(schema_id, id, list.len())?;
                set(&mut list[nth], changes);
                nth
            }
            AuthoringMutation::Delete { id, .. } => {
                let nth = place(schema_id, id, list.len())?;
                list.remove(nth);
                nth
            }
            AuthoringMutation::Upsert { .. } => unreachable!("the command settles these"),
        };
        let bytes = written(&list).into_iter().enumerate();
        let changed = bytes.filter(|(nth, byte)| rom[at + nth] != *byte);
        Ok(StagedAuthoring {
            resolved_id: nth.to_string(),
            patches: changed
                .map(|(nth, byte)| BytePatch {
                    offset: at + nth,
                    bytes: vec![byte],
                })
                .collect(),
            diagnostics: Vec::new(),
        })
    }

    fn canonical_schema_id<'a>(&self, schema_id: &'a str) -> &'a str {
        match schema_id {
            "chimes" => "bells",
            other => other,
        }
    }

    /// A script's id is its own, not a place in a list.
    fn stage_script(
        &self,
        _: &[u8],
        _: &str,
        id: Option<&EntityId>,
        _: &ScriptProgram,
        _: Option<BaseProvenance<'_>>,
    ) -> Result<StagedAuthoring, AdapterError> {
        Ok(StagedAuthoring {
            resolved_id: id.expect("an id").to_string(),
            patches: vec![BytePatch {
                offset: SCRIPT_AT,
                bytes: vec![1],
            }],
            diagnostics: Vec::new(),
        })
    }

    fn id_after_delete(
        &self,
        (deleted_in, gone): (&str, &EntityId),
        (schema_id, id): (&str, &EntityId),
    ) -> Option<EntityId> {
        if deleted_in != schema_id {
            return Some(id.clone());
        }
        let [gone, nth] = [gone, id].map(|id| id.as_str().parse::<usize>().expect("a place"));
        (gone != nth).then(|| (nth - usize::from(nth > gone)).to_string().into())
    }
}

struct Room {
    _dir: TempDir,
    reg: CommandRegistry,
    ctx: CommandContext,
}

type Answer = Result<AuthoringReconcileResponse, Vec<AuthoringDiagnostic>>;

impl Room {
    async fn new() -> Self {
        let dir = TempDir::new("lists");
        let store = ProjectStore::open_unchecked(&dir.0).expect("store");
        let events = EventBus::default();
        let writer = ProjectWriter::spawn(store, events.clone()).expect("writer");
        let mut reg = CommandRegistry::new();
        register_core_commands(&mut reg).expect("core");
        let catalog = AdapterCatalog::new(vec![Arc::new(ListGame::new())]);
        register_authoring_commands(&mut reg, Arc::new(GbaPlatformAdapter::new()), catalog)
            .expect("authoring");
        let made = writer.create_project("p", "Lists", &game()).await;
        made.expect("project");
        let ctx = CommandContext {
            caller: CallerKind::Ui,
            active_capabilities: BTreeSet::new(),
            writer,
            events,
        };
        Self {
            _dir: dir,
            reg,
            ctx,
        }
    }

    async fn ask(&self, mode: &str, resources: &Value) -> Answer {
        let params = json!({"project_id": "p", "request_id": "r", "expected_revision": 0,
            "mode": mode, "resources": resources});
        match self
            .reg
            .dispatch("authoring_reconcile", params, &self.ctx)
            .await
        {
            Ok(out) => Ok(serde_json::from_value(out).expect("response")),
            Err(error) => Err(error.to_payload().diagnostics),
        }
    }

    /// Suggests it, approves it, and reads the lamps back.
    async fn save(&self, resources: Value) -> (AuthoringReconcileResponse, Vec<[u8; 3]>) {
        let out = self.ask("propose", &resources).await.expect("suggested");
        let id = &out.proposal.as_ref().expect("a suggestion").id;
        let saved = self.ctx.writer.commit_proposal("p", id).await;
        saved.expect("saved");
        let read = self.ctx.writer.read_project_revision("p", Some(1)).await;
        let rom = read.expect("read").2;
        assert_eq!(held(&rom, LISTS[1].1), BELLS, "the bells are left alone");
        (out, held(&rom, LISTS[0].1))
    }

    /// What is wrong with it: whose problem, the code and where.
    async fn problems(&self, resources: Value) -> Vec<(String, String, String)> {
        let found = match self.ask("dry_run", &resources).await {
            Ok(out) => {
                assert!(!out.ok, "{resources} is fine: {:?}", out.planned_operations);
                out.diagnostics
            }
            Err(found) => found,
        };
        let told = |d: AuthoringDiagnostic| {
            let [who, path] = [d.resource_ref, d.field_path].map(Option::unwrap_or_default);
            (who, d.code, path)
        };
        found.into_iter().map(told).collect()
    }
}

fn values(fields: &[(&str, u8)]) -> Value {
    let field =
        |(name, value): &(&str, u8)| (name.to_string(), json!({"kind": "u8", "value": value}));
    Value::Object(fields.iter().map(field).collect())
}

fn set(name: &str, id: impl Into<Value>, fields: &[(&str, u8)]) -> Value {
    json!({"ref": name, "kind": "entity", "op": "update", "schema_id": "lamps",
        "id": id.into(), "fields": values(fields)})
}

fn add(name: &str, fields: &[(&str, u8)]) -> Value {
    json!({"ref": name, "kind": "entity", "op": "create", "schema_id": "lamps",
        "fields": values(fields)})
}

fn gone(name: &str, id: impl Into<Value>) -> Value {
    json!({"ref": name, "kind": "entity", "op": "delete", "schema_id": "lamps", "id": id.into()})
}

fn upsert(name: &str, key: Value, fields: &[(&str, u8)]) -> Value {
    json!({"ref": name, "kind": "entity", "op": "upsert", "schema_id": "lamps",
        "match_key": key, "fields": values(fields)})
}

fn id_key(id: &str) -> Value {
    json!({"id": {"kind": "text", "value": id}})
}

fn to(name: &str) -> Value {
    json!({"$ref": name})
}

fn one(who: &str, code: &str, path: &str) -> Vec<(String, String, String)> {
    vec![(who.into(), code.into(), path.into())]
}

#[tokio::test]
async fn a_key_never_means_whoever_moved_into_a_deleted_place() {
    let room = Room::new().await;
    let link = json!({"id": {"kind": "entity_ref", "value": "0"}});
    for key in [id_key("0"), link, values(&[("glow", 10)])] {
        let bundle = json!([gone("a", "0"), upsert("b", key.clone(), &[("note", 9)])]);
        assert_eq!(
            room.problems(bundle).await,
            one("b", "ENTITY_DELETED_IN_BUNDLE", "/match_key"),
            "{key}"
        );
    }
    let bundle = json!([gone("a", "0"), upsert("b", id_key("1"), &[("glow", 99)])]);
    let (out, lamps) = room.save(bundle).await;
    assert_eq!(out.resolved_refs["b"], "0");
    assert_eq!(out.planned_operations[1].resolved_op, "update");
    assert_eq!(lamps, [[99, 2, 0], LAMPS[2], LAMPS[3]]);
}

#[tokio::test]
async fn a_key_means_the_records_before_the_bundle() {
    let room = Room::new().await;
    let only_here = one("b", "KEY_FITS_ONLY_THIS_BUNDLE", "/match_key");
    for first in [add("a", &[("glow", 50)]), set("a", "0", &[("glow", 50)])] {
        let bundle = json!([first, upsert("b", values(&[("glow", 50)]), &[("shade", 9)])]);
        assert_eq!(room.problems(bundle).await, only_here, "{first}");
    }
    let bundle = json!([
        set("a", "0", &[("glow", 20)]),
        upsert("b", values(&[("glow", 20)]), &[("shade", 9)]),
        // The first lamp with this shade, and nobody.
        upsert("c", values(&[("shade", 3)]), &[("note", 4)]),
        upsert("d", values(&[("glow", 80), ("shade", 8)]), &[("shade", 5)]),
    ]);
    let (out, lamps) = room.save(bundle).await;
    let ops = out.planned_operations.iter().map(|p| &*p.resolved_op);
    assert_eq!(
        Vec::from_iter(ops),
        ["update", "update", "update", "create"]
    );
    assert_eq!(
        lamps,
        [[20, 1, 0], [20, 9, 0], [30, 3, 4], LAMPS[3], [80, 5, 0]]
    );
}

#[tokio::test]
async fn a_ref_in_a_key_means_the_record_as_it_is_now() {
    let room = Room::new().await;
    let key = json!({"id": to("new")});
    let bundle = json!([
        add("new", &[("glow", 50)]),
        gone("a", "0"),
        upsert("b", key, &[("shade", 5)]),
    ]);
    let (out, lamps) = room.save(bundle).await;
    assert_eq!(out.resolved_refs["b"], "3");
    assert_eq!(lamps, [LAMPS[1], LAMPS[2], LAMPS[3], [50, 5, 0]]);
}

#[tokio::test]
async fn a_ref_in_a_tagged_key_means_the_same_as_one_on_its_own() {
    let room = Room::new().await;
    for kind in ["entity_ref", "text"] {
        let key = json!({"id": {"kind": kind, "value": to("last")}});
        let changes = |last: Value| {
            json!([
                last,
                gone("a", "0"),
                upsert("b", key.clone(), &[("shade", 5)])
            ])
        };
        let bundle = changes(set("last", "3", &[("glow", 41)]));
        let out = room.ask("dry_run", &bundle).await.expect("fine");
        assert_eq!(out.resolved_refs["b"], "2", "{kind}: the lamp that was 3");
        // Someone the bundle adds has no place in the game before it.
        let bundle = changes(add("last", &[("glow", 50)]));
        let out = room.ask("dry_run", &bundle).await.expect("fine");
        assert_eq!(out.resolved_refs["b"], "3", "{kind}: the new lamp");
    }
    let key = json!({"id": {"kind": "entity_ref", "value": to("last")}});
    let bundle = json!([
        set("last", "3", &[("glow", 41)]),
        gone("a", "0"),
        upsert("b", key, &[("shade", 5)]),
    ]);
    let (_, lamps) = room.save(bundle).await;
    assert_eq!(lamps, [LAMPS[1], LAMPS[2], [41, 5, 0]]);

    // An id is a word, so there is no tagged form of it to miss.
    let tagged = json!({"kind": "entity_ref", "value": to("last")});
    let bundle = json!([
        set("last", "3", &[("glow", 41)]),
        gone("a", "0"),
        set("b", tagged, &[("shade", 5)]),
    ]);
    let refused = one("b", "INVALID_ENTITY_ID", "/resources/2/id");
    assert_eq!(room.problems(bundle).await, refused);
}

#[tokio::test]
async fn ids_mean_the_records_before_the_bundle_and_are_told_as_they_end_up() {
    let room = Room::new().await;
    let bundle = json!([
        set("last", "3", &[("glow", 41)]),
        add("new", &[("glow", 50)]),
        gone("a", "0"),
        gone("b", "2"),
        set("second", "1", &[("shade", 9)]),
        set("again", to("new"), &[("shade", 5)]),
    ]);
    let (out, lamps) = room.save(bundle).await;
    assert_eq!(lamps, [[20, 9, 0], [41, 2, 0], [50, 5, 0]]);
    let told = [
        ("last", "1"),
        ("new", "2"),
        // Whoever asked for it to go knows it by the id they sent.
        ("a", "0"),
        ("b", "2"),
        ("second", "0"),
        ("again", "2"),
    ];
    for (name, id) in told {
        assert_eq!(out.resolved_refs[name], id, "{name}");
        let mut planned = out.planned_operations.iter();
        let planned = planned.find(|p| p.resource_ref == name).expect(name);
        assert_eq!(planned.resolved_id, id, "{name}");
    }

    let bells = json!({"ref": "bell", "kind": "entity", "op": "delete", "schema_id": "bells",
        "id": "0"});
    let bundle = json!([bells, set("lamp", "1", &[("glow", 1)])]);
    let out = room.ask("dry_run", &bundle).await.expect("fine");
    assert_eq!(
        out.resolved_refs["lamp"], "1",
        "another list has its own ids"
    );

    let program = json!({"entry": "main", "blocks": [{"label": "main", "ops": [{"op": "end"}]}]});
    let script = json!({"ref": "script", "kind": "script", "schema_id": "lamps", "id": "3",
        "program": program});
    let bundle = json!([script, gone("later", "2"), gone("first", "0")]);
    let out = room.ask("dry_run", &bundle).await.expect("fine");
    // Neither a script nor a record that is gone moves with the list.
    let told = ["script", "later", "first"].map(|name| &*out.resolved_refs[name]);
    assert_eq!(told, ["3", "2", "0"]);
}

#[tokio::test]
async fn nothing_reaches_a_deleted_record_or_one_only_the_bundle_has() {
    let room = Room::new().await;
    let gone_id = "ENTITY_DELETED_IN_BUNDLE";
    for (second, code, path) in [
        (set("b", "1", &[("glow", 1)]), gone_id, "/id"),
        (gone("b", "1"), gone_id, "/id"),
        (
            set("b", to("a"), &[("glow", 1)]),
            gone_id,
            "/resources/1/id",
        ),
        (
            upsert("b", json!({"id": to("a")}), &[("glow", 1)]),
            gone_id,
            "/resources/1/match_key/id",
        ),
        (set("b", "4", &[("glow", 1)]), "ENTITY_REF_MISSING", "/id"),
    ] {
        let bundle = json!([gone("a", "1"), second]);
        assert_eq!(
            room.problems(bundle).await,
            one("b", code, path),
            "{second}"
        );
    }
    let bundle = json!([add("a", &[("glow", 1)]), set("b", "4", &[("glow", 1)])]);
    assert_eq!(
        room.problems(bundle).await,
        one("b", "ENTITY_REF_MISSING", "/id")
    );
}

#[tokio::test]
async fn no_value_is_set_twice_even_where_the_bytes_dont_meet() {
    let room = Room::new().await;
    let clash = one("b", "CONFLICTING_CHANGE", "");
    for (first, second) in [
        (
            set("a", "0", &[("glow", 11)]),
            set("b", "0", &[("glow", 12)]),
        ),
        // Already so, and nothing is written.
        (
            set("a", "0", &[("glow", 10)]),
            set("b", "0", &[("glow", 12)]),
        ),
        // No record shows a note.
        (set("a", "0", &[("note", 1)]), set("b", "0", &[("note", 2)])),
        (set("a", "0", &[("note", 0)]), set("b", "0", &[("note", 2)])),
        (set("a", "0", &[("glow", 11)]), gone("b", "0")),
        (add("a", &[("glow", 1)]), gone("b", to("a"))),
    ] {
        let bundle = json!([first, second]);
        assert_eq!(room.problems(bundle.clone()).await, clash, "{bundle}");
    }
    // What was refused isn't there for whoever comes next.
    let bundle = json!([
        set("a", "0", &[("glow", 11)]),
        set("b", "0", &[("glow", 12)]),
        set("c", "1", &[("shade", 9)]),
    ]);
    assert_eq!(room.problems(bundle).await, clash);

    let bundle = json!([
        set("a", "0", &[("glow", 11), ("note", 1)]),
        set("b", "0", &[("shade", 9), ("note", 1)]),
        set("c", "0", &[("glow", 11)]),
        set("d", "1", &[("note", 2)]),
    ]);
    let (_, lamps) = room.save(bundle).await;
    assert_eq!(lamps, [[11, 9, 1], [20, 2, 2], LAMPS[2], LAMPS[3]]);
}

#[tokio::test]
async fn a_bundle_that_changes_nothing_says_so_and_is_not_suggested() {
    let room = Room::new().await;
    let same = json!([set("a", "0", &[("glow", 10)])]);
    let out = room.ask("dry_run", &same).await.expect("fine");
    assert_eq!((out.ok, out.patch_count, out.bytes_changed), (true, 0, 0));
    assert_eq!(out.diagnostics[0].code, "NOTHING_TO_CHANGE");
    assert_eq!(out.diagnostics[0].severity, DiagnosticSeverity::Info);
    let refused = room.ask("propose", &same).await.expect_err("nothing");
    assert_eq!(refused[0].code, "NOTHING_TO_CHANGE");
    let waiting = room.ctx.writer.list_proposals("p").await;
    assert!(waiting.expect("list").is_empty());
    // A refusal is told alone.
    let bundle = json!([gone("a", "9")]);
    assert_eq!(
        room.problems(bundle).await,
        one("a", "ENTITY_REF_MISSING", "/id")
    );
}

#[test]
fn links_in_a_list_are_held_to_the_lists_kind() {
    let mut game = ListGame::new();
    let link = FieldType::EntityRef {
        target_schema: "chimes".into(),
    };
    let list = |item_type: FieldType| {
        FieldType::List(ListFieldSpec {
            item_type: Box::new(item_type),
            item_constraints: FieldConstraints::default(),
            min_len: 0,
            max_len: 4,
            empty_value: None,
            gapless: false,
            unique: false,
        })
    };
    game.0[0].fields[0].field_type = list(link.clone());
    game.0[0].fields[1].field_type = list(list(link));
    let planned =
        [("lamp", "lamps"), ("bell", "bells")].map(|(name, schema_id)| PlannedOperation {
            resource_ref: name.into(),
            kind: "entity".into(),
            schema_id: schema_id.into(),
            resolved_op: "update".into(),
            resolved_id: "0".into(),
            patch_count: 1,
            bytes_changed: 1,
        });
    let items = |items: Value| json!({"kind": "list", "value": items});
    let tagged = |name: &str| json!({"kind": "entity_ref", "value": to(name)});
    for (field, given, wrong) in [
        ("glow", items(json!([to("bell"), tagged("bell")])), None),
        (
            "glow",
            items(json!([to("bell"), to("lamp")])),
            Some("/fields/glow/value/1"),
        ),
        (
            "glow",
            items(json!([tagged("lamp")])),
            Some("/fields/glow/value/0/value"),
        ),
        (
            "shade",
            items(json!([items(json!([to("lamp")]))])),
            Some("/fields/shade/value/0/value/0"),
        ),
        // It links to nothing, so there is no kind to hold it to.
        ("note", to("lamp"), None),
    ] {
        let values = BTreeMap::from([(field.to_owned(), given)]);
        let checked = check_field_refs(&planned, &game, "lamps", (&values, "/fields"));
        let at = checked.err().map(|problem| {
            assert_eq!(problem.code, "REF_WRONG_KIND");
            problem.field_path.expect("where")
        });
        assert_eq!(at.as_deref(), wrong, "{values:?}");
    }
}
