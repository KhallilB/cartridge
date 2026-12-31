//! Turns a `ScriptProgram` into this folder's own script commands.

use std::collections::{BTreeMap, BTreeSet};

use super::c_scan::{is_name, is_word, CSource};
use super::commands::Commands;
use super::event_edits::names_people;
use super::labels::{
    asm_blocks, first_word, mask_asm, mask_uses, pory_blocks, script_path, ScriptFile,
};
use super::layout::EVENT_MACROS;
use super::macros::{puts_something, Macros};
use super::old_blocks::{not_owned, own_parts, run_ons, words, Words};
use super::problem::{keep, problem, unreadable, Details};
use super::script_write::{label_in_use, write, Content, NewBlock};
use super::source::{whole_file, MapFile, Source};
use super::values::{field, link, map_id, names, unknown_entity};
use crate::adapters::gen3_script::{gen3_script_verbs, lookup_opcode_spec};
use crate::sdk::*;

/// Includes every map's scripts, in the order the game has them.
const ALL_SCRIPTS: &str = "data/event_scripts.s";
const MOVEMENTS: &str = "asm/macros/movement.inc";
/// Where C code finds the scripts it runs.
const C_LABELS: &str = "include/event_scripts.h";
const MOST_STEPS: u32 = 256;

pub(super) fn schema(can_edit: bool) -> EntitySchema {
    let mut operations = vec![SchemaOperation::Read];
    operations.extend(
        can_edit
            .then_some([SchemaOperation::Create, SchemaOperation::Update])
            .into_iter()
            .flatten(),
    );
    EntitySchema {
        id: "map_scripts".into(),
        label: "Scripts".into(),
        fields: vec![
            field("file", "File", FieldType::Text { max_len: 256 }),
            field("source", "Script", FieldType::Text { max_len: 65_536 }),
            field("map_id", "Map", link("maps")),
            field("label", "Label", names()),
        ]
        .into_iter()
        .map(super::values::read_only)
        .collect(),
        operations,
        creation_template: None,
        members: None,
    }
}

/// The Gen 3 actions, asking for the names a source folder uses instead of numbers.
/// Without a folder to write to, none can be used.
pub(super) fn verbs(source: Option<&Source<'_>>) -> Vec<ScriptVerbDescriptor> {
    let macros = source.and_then(|s| Macros::load(s, EVENT_MACROS).ok());
    let moves = source.and_then(|s| movements(s).ok()).unwrap_or_default();
    let has = |name: &str| macros.as_ref().is_some_and(|m| m.find(name).is_some());
    let mut all = gen3_script_verbs();
    for verb in &mut all {
        verb.available &= match verb.name.as_str() {
            "move_actor" => has("applymovement") && has("waitmovement") && !moves.is_empty(),
            "branch_if" => has("goto_if_set") || has("goto_if_eq"),
            name => commands_of(name).is_some_and(|all| all.iter().all(|c| has(c))),
        };
    }
    for param in all.iter_mut().flat_map(|verb| &mut verb.params) {
        let say = match param.name.as_str() {
            "flag" => "A FLAG_ name from include/constants/flags.h",
            "actor" => "A map_events id such as MAP_NAME:0, or a person's local_id",
            "map_ref" => "A MAP_ name",
            "trainer_ref" => "A TRAINER_ name",
            "species_ref" => "A SPECIES_ name",
            _ => continue,
        };
        param.description = Some(say.into());
    }
    all
}

fn is_step(name: &str) -> bool {
    gen3_script_verbs().iter().any(|v| v.name == name)
}

fn commands_of(verb: &str) -> Option<&'static [&'static str]> {
    Some(match verb {
        "lock_player" => &["lock"],
        "release_player" => &["release"],
        "face_player" => &["faceplayer"],
        "message" => &["msgbox"],
        "set_flag" => &["setflag"],
        "clear_flag" => &["clearflag"],
        "jump" => &["goto"],
        "call" => &["call"],
        "return" => &["return"],
        "end" => &["end"],
        "warp" => &["warp", "waitstate"],
        "start_trainer_battle" => &["trainerbattle_no_intro"],
        "start_wild_encounter" => &["setwildbattle", "dowildbattle"],
        _ => return None,
    })
}

pub(super) fn list(source: &Source<'_>) -> WorkspaceResult<Vec<EntitySummary>> {
    let files = source.scripts()?.files.iter();
    let summaries = files.flat_map(|file| {
        file.blocks.iter().map(|block| EntitySummary {
            id: EntityId(block.label.clone()),
            label: format!("{} ({})", block.label, file.path),
        })
    });
    Ok(summaries.collect())
}

pub(super) fn read(source: &Source<'_>, id: &EntityId) -> WorkspaceResult<EntityRecord> {
    let found = source.scripts()?.find(id.as_str());
    let (file, block) = found.ok_or_else(|| unknown_entity("map_scripts", id.as_str()))?;
    let text = file.text.get(block.span.clone()).unwrap_or_default();
    let mut fields = BTreeMap::from([
        ("label".to_string(), FieldValue::Text(block.label.clone())),
        ("file".to_string(), FieldValue::Text(file.path.clone())),
        ("source".to_string(), FieldValue::Text(text.into())),
    ]);
    let folder = file
        .path
        .strip_prefix("data/maps/")
        .and_then(|p| p.split('/').next());
    if let Some(map) = source
        .maps()?
        .iter()
        .find(|m| Some(m.folder.as_str()) == folder)
    {
        fields.insert("map_id".into(), FieldValue::EntityRef(map.id.clone()));
    }
    Ok(EntityRecord {
        schema_id: "map_scripts".into(),
        id: id.clone(),
        fields,
    })
}

pub(super) fn stage(
    source: &Source<'_>,
    id: Option<&EntityId>,
    program: &ScriptProgram,
) -> WorkspaceResult<StagedFiles> {
    let mut problems = validate_script_program(program, &gen3_script_verbs());
    let (map, label) = target(source, id, program)?;
    let file = script_file(source, map)?;
    let macros = Macros::load(source, EVENT_MACROS)?;
    let moves = movements(source)?;
    let compile = Compile {
        source,
        map,
        file: &file,
        label: &label,
        macros: &macros,
        moves: &moves,
        blocks: Vec::new(),
    };
    let blocks = compile.run(program, &mut problems);
    if !problems.is_empty() {
        return Err(problems);
    }
    let scripts = source.scripts()?;
    let maps = source.maps()?;
    let header = source.read_if_any(C_LABELS)?.unwrap_or_default();
    let for_c = CSource::scan(C_LABELS, &header).ok();
    let elsewhere = |label: &str| {
        let quoted = format!("\"{label}\"");
        maps.iter().any(|m| m.text.contains(&quoted))
            || match &for_c {
                Some(c) => c.mentions(label).is_some(),
                None => header.contains(label),
            }
    };
    let old = id.and_then(|_| scripts.find(&label));
    let owned = match old.filter(|(at, _)| at.path == file.path) {
        Some(_) => own_parts(&scripts.files, &file, &label, &macros, elsewhere),
        None => BTreeSet::new(),
    };
    for block in &blocks {
        if let Some((at, _)) = scripts.find(&block.label) {
            if at.path != file.path {
                problems.push(label_in_use(&block.label, &at.path));
            } else if !owned.contains(&block.label) {
                problems.push(not_owned(&file, &block.label, &owned, &macros));
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let known = Words {
        commands: &macros,
        movements: &moves,
    };
    let text = write(&file, &blocks, &owned, &known)?;
    let changed = text != file.text;
    let into = run_ons(&file, &macros).into.into_iter();
    let mut above = into.filter(|(above, into)| *into == label && !owned.contains(*above));
    let above = match above.next() {
        Some((above, _)) => Some(above),
        None if file.blocks.first().is_some_and(|b| b.label == label) => {
            file_before(source, &file.path)?.and_then(|f| run_ons(f, &macros).off_the_end)
        }
        None => None,
    };
    let shared = above.filter(|_| changed && old.is_some()).map(|above| {
        let message = format!("{above} runs on into {label}, so it would change too.");
        let fix = format!("Give {above} an ending of its own if it shouldn't.");
        problem("SCRIPT_RUNS_ON", Some("/id"), message, fix)
            .with("label", above)
            .severity(DiagnosticSeverity::Warning)
    });
    Ok(StagedFiles {
        resolved_id: label.clone(),
        patches: changed
            .then(|| whole_file(&file.path, text))
            .into_iter()
            .collect(),
        diagnostics: shared.into_iter().collect(),
    })
}

/// The script file the game puts straight before the one at `path`.
fn file_before<'s>(source: &'s Source<'_>, path: &str) -> WorkspaceResult<Option<&'s ScriptFile>> {
    let main = source.read_if_any(ALL_SCRIPTS)?.unwrap_or_default();
    let masked = mask_asm(&main);
    let mut before = None;
    for (line, masked) in main.lines().zip(masked.lines()) {
        let word = first_word(masked);
        if word.0 == ".include" {
            let included = line.split('"').nth(1).unwrap_or_default();
            let stem = included.trim_end_matches(".inc");
            if path.trim_end_matches(".pory").trim_end_matches(".inc") == stem {
                return Ok(before);
            }
            let mut files = source.scripts()?.files.iter();
            before = files.find(|f| f.path == included || f.path == format!("{stem}.pory"));
        } else if puts_something(&word) {
            before = None;
        }
    }
    Ok(None)
}

/// The map and label from `MAP_X:Label`, an existing label, or the program's `map` note.
fn target<'s>(
    source: &'s Source<'_>,
    id: Option<&EntityId>,
    program: &ScriptProgram,
) -> WorkspaceResult<(&'s MapFile, String)> {
    let missing = || {
        vec![problem(
            "MISSING_SCRIPT_MAP",
            Some("/id"),
            "A new script needs a map to belong to.",
            "Give an id such as MAP_NAME:Script_Label.",
        )]
    };
    let id = id.map(EntityId::as_str);
    let (map, label) = match id.map(|id| id.split_once(':').ok_or(id)) {
        Some(Ok((map, label))) => (Some(map.to_string()), Some(label.to_string())),
        Some(Err(label)) => {
            source.scripts()?;
            let record = read(source, &EntityId(label.into())).map_err(|_| missing())?;
            match record.fields.get("map_id") {
                Some(FieldValue::EntityRef(map)) => (Some(map.clone()), Some(label.into())),
                _ => {
                    let message = format!("{label} belongs to no map, so several maps may use it.");
                    return Err(vec![problem(
                        "SHARED_SCRIPT",
                        Some("/id"),
                        message,
                        "Make a new script on one map instead.",
                    )]);
                }
            }
        }
        None => (program.metadata.get("map").cloned(), None),
    };
    let map = map.ok_or_else(missing)?;
    map_id(source, "map_id", &map)?;
    let map = source.map(&map)?.ok_or_else(missing)?;
    let label = label.unwrap_or_else(|| format!("{}_EventScript_{}", map.folder, program.entry));
    if !is_label(&label) {
        return Err(vec![bad_label("/id", &label)]);
    }
    Ok((map, label))
}

pub(super) fn is_label(label: &str) -> bool {
    label.len() <= 100
        && label.bytes().all(is_word)
        && label.bytes().next().is_some_and(|b| !b.is_ascii_digit())
}

pub(super) fn bad_label(path: &str, label: &str) -> AuthoringDiagnostic {
    let message = format!("{label:?} can't be a script label.");
    problem(
        "INVALID_SCRIPT_LABEL",
        Some(path),
        message,
        "Use letters, digits and _, starting with a letter.",
    )
    .with("label", label)
}

/// The first block has the script's own label, and the others' labels start with it.
pub(super) fn label_of(script: &str, program: &ScriptProgram, block: &str) -> String {
    if block == program.entry {
        script.into()
    } else {
        format!("{script}_{block}")
    }
}

/// Refuses a block with no usable label, or one that would run on into what is below it.
pub(super) fn check_block(
    n: usize,
    block: &ScriptBlock,
    label: &str,
    ends: bool,
    problems: &mut Vec<AuthoringDiagnostic>,
) {
    if !is_label(label) {
        problems.push(bad_label(&format!("/blocks/{n}/label"), &block.label));
    }
    if !ends {
        let message = format!("Block {:?} runs on past its last step.", block.label);
        let at = format!("/blocks/{n}/ops");
        let fix = "End it with end, return or jump.";
        problems.push(problem(
            "UNTERMINATED_SCRIPT_BLOCK",
            Some(&at),
            message,
            fix,
        ));
    }
}

/// Everyone a script's steps move, whether by id, number or name.
pub(super) fn people(
    source: &Source<'_>,
    id: Option<&EntityId>,
    program: &ScriptProgram,
) -> WorkspaceResult<Vec<StepRecord>> {
    let (map, _) = target(source, id, program)?;
    let file = script_file(source, map)?;
    let masked = mask_uses(&file.text);
    let commands = Commands::read(&file.path, &masked);
    let symbols = source.symbols()?;
    let names = local_ids(map)?;
    let mut all = Vec::new();
    for (b, block) in program.blocks.iter().enumerate() {
        for (o, op) in block.ops.iter().enumerate() {
            let ScriptOp::MoveActor { actor, .. } = op else {
                continue;
            };
            let named = names.iter().position(|n| n.as_deref() == Some(actor));
            let place = named.or_else(|| {
                place_of(map, actor).or_else(|| {
                    let number = commands.number(symbols, actor)?;
                    usize::try_from(number).ok()?.checked_sub(1)
                })
            });
            if let Some(place) = place {
                all.push(StepRecord {
                    at: format!("/blocks/{b}/ops/{o}/actor"),
                    schema_id: "map_events".into(),
                    id: EntityId(format!("{}:{place}", map.id)),
                    by_name: named.is_some(),
                });
            }
        }
    }
    Ok(all)
}

/// The name of each person on a map, for those who have one.
fn local_ids(map: &MapFile) -> WorkspaceResult<Vec<Option<String>>> {
    let json = map.json();
    let people = json.array(json.root()?.raw("object_events").unwrap_or("[]"))?;
    let name = |raw| Ok(json.object(raw)?.text("local_id"));
    people.into_iter().map(name).collect()
}

/// The last part of an id on this map.
fn own_index<'a>(map: &MapFile, actor: &'a str) -> Option<&'a str> {
    actor.strip_prefix(&map.id)?.strip_prefix(':')
}

/// The place an id or a plain number gives someone in their map's list, whether or not they're there.
fn place_of(map: &MapFile, actor: &str) -> Option<usize> {
    match own_index(map, actor) {
        Some(index) => index.parse().ok(),
        // A record's id counts from 0, and scripts count from 1.
        None => {
            let number = actor.strip_prefix("actors:").unwrap_or(actor);
            number.parse::<usize>().ok()?.checked_sub(1)
        }
    }
}

/// The file a person would edit for this map's scripts.
fn script_file(source: &Source<'_>, map: &MapFile) -> WorkspaceResult<ScriptFile> {
    if let Some(owner) = map.json().root()?.text("shared_scripts_map") {
        let message = format!(
            "{} uses the scripts of {owner}, so changing them would change {owner} too.",
            map.id
        );
        return Err(vec![problem(
            "SHARED_SCRIPT",
            Some("/id"),
            message,
            "Add the script to that map instead.",
        )]);
    }
    let path = script_path(source, &format!("data/maps/{}", map.folder), "scripts");
    let pory = path.ends_with(".pory");
    if pory && !uses_poryscript(source)? {
        let why = "this folder has no Poryscript to turn this file into scripts.inc";
        return Err(vec![unreadable(&path, 1, why)]);
    }
    let text = source.read(&path)?;
    let made_from = |line: &str| line.starts_with("# ") && line.contains(".pory\"");
    if !pory && text.lines().any(made_from) {
        let why = "this file is made from a .pory file that isn't here";
        return Err(vec![unreadable(&path, 1, why)]);
    }
    let blocks = if pory {
        pory_blocks(&text)
    } else {
        asm_blocks(&text)
    };
    Ok(ScriptFile { path, text, blocks })
}

fn uses_poryscript(source: &Source<'_>) -> WorkspaceResult<bool> {
    let makefile = source.read_if_any("Makefile")?.unwrap_or_default();
    Ok(!source.files.list("tools/poryscript")?.is_empty() || makefile.contains("poryscript"))
}

struct Compile<'s, 'f> {
    source: &'s Source<'f>,
    map: &'s MapFile,
    file: &'s ScriptFile,
    label: &'s str,
    macros: &'s Macros,
    moves: &'s BTreeSet<String>,
    /// Text and movement blocks, which follow the script's own.
    blocks: Vec<NewBlock>,
}

type Command = (String, Vec<String>);

impl Compile<'_, '_> {
    fn run(
        mut self,
        program: &ScriptProgram,
        problems: &mut Vec<AuthoringDiagnostic>,
    ) -> Vec<NewBlock> {
        let mut scripts = Vec::new();
        for (n, block) in program.blocks.iter().enumerate() {
            let label = label_of(self.label, program, &block.label);
            check_block(n, block, &label, ends(&block.ops), problems);
            let mut commands = Vec::new();
            for (at, op) in block.ops.iter().enumerate() {
                let path = format!("/blocks/{n}/ops/{at}");
                for command in keep(problems, self.op(program, op, &path)).unwrap_or_default() {
                    let found = self.macros.check(&path, &command.0, command.1.len());
                    problems.extend(found.err().map(|p| *p));
                    commands.push(command);
                }
            }
            scripts.push(NewBlock {
                shared: label == self.label,
                label,
                content: Content::Commands(commands),
            });
        }
        // The entry goes first, so the label being replaced stays where it was.
        scripts.sort_by_key(|b| b.label != self.label);
        scripts.append(&mut self.blocks);
        let mut seen = BTreeSet::new();
        for block in &scripts {
            if !seen.insert(&block.label) {
                problems.push(bad_label("/blocks", &block.label));
            }
        }
        scripts
    }

    fn add(&mut self, what: &str, content: Content) -> String {
        let n = self.blocks.len() + 1;
        let label = format!("{}_{what}{n}", self.label);
        self.blocks.push(NewBlock {
            label: label.clone(),
            shared: false,
            content,
        });
        label
    }

    fn symbol(&self, path: &str, name: &str, kind: &str, prefix: &str) -> WorkspaceResult<String> {
        let name = name
            .strip_prefix(kind)
            .and_then(|n| n.strip_prefix(':'))
            .unwrap_or(name);
        self.source.symbols()?.check(path, name, &[prefix])?;
        Ok(name.into())
    }

    fn op(
        &mut self,
        program: &ScriptProgram,
        op: &ScriptOp,
        path: &str,
    ) -> WorkspaceResult<Vec<Command>> {
        let one = |name: &str, args: Vec<String>| Ok(vec![(name.to_string(), args)]);
        let at = |field: &str| format!("{path}/{field}");
        match op {
            ScriptOp::LockPlayer => one("lock", vec![]),
            ScriptOp::ReleasePlayer => one("release", vec![]),
            ScriptOp::FacePlayer => one("faceplayer", vec![]),
            ScriptOp::Return => one("return", vec![]),
            ScriptOp::End => one("end", vec![]),
            ScriptOp::Message { text } => {
                let text = self.source.charmap()?.encode(&at("text"), text)?;
                let label = self.add("Text", Content::Text(text));
                one("msgbox", vec![label, "MSGBOX_DEFAULT".into()])
            }
            ScriptOp::SetFlag { flag } => one(
                "setflag",
                vec![self.symbol(&at("flag"), flag, "flags", "FLAG_")?],
            ),
            ScriptOp::ClearFlag { flag } => one(
                "clearflag",
                vec![self.symbol(&at("flag"), flag, "flags", "FLAG_")?],
            ),
            ScriptOp::Jump { target } => one("goto", vec![label_of(self.label, program, target)]),
            ScriptOp::Call { target } => one("call", vec![label_of(self.label, program, target)]),
            ScriptOp::BranchIf { condition, target } => {
                let target = label_of(self.label, program, target);
                let (name, mut args) = self.condition(condition, &at("condition"))?;
                args.push(target);
                one(name, args)
            }
            ScriptOp::MoveActor { actor, steps } => {
                let actor = self.actor(&at("actor"), actor)?;
                let steps = self.steps(&at("steps"), steps)?;
                let label = self.add("Movement", Content::Movement(steps));
                Ok(vec![
                    ("applymovement".into(), vec![actor, label]),
                    ("waitmovement".into(), vec!["0".into()]),
                ])
            }
            ScriptOp::Warp {
                map_ref,
                x,
                y,
                direction,
            } => self.warp(path, map_ref, (*x, *y), *direction),
            ScriptOp::StartTrainerBattle { trainer_ref } => {
                let trainer =
                    self.symbol(&at("trainer_ref"), trainer_ref, "trainers", "TRAINER_")?;
                let label = self.add("Text", Content::Text(String::new()));
                one("trainerbattle_no_intro", vec![trainer, label])
            }
            ScriptOp::StartWildEncounter { species_ref, level } => {
                let species =
                    self.symbol(&at("species_ref"), species_ref, "species", "SPECIES_")?;
                if !(1..=100).contains(level) {
                    return Err(vec![out_of_range(
                        &at("level"),
                        "level",
                        (*level).into(),
                        1,
                        100,
                    )]);
                }
                let mut args = vec![species, level.to_string()];
                if self
                    .macros
                    .find("setwildbattle")
                    .is_some_and(|m| m.needed_args().count() == 3)
                {
                    args.push("ITEM_NONE".into());
                }
                Ok(vec![
                    ("setwildbattle".into(), args),
                    ("dowildbattle".into(), vec![]),
                ])
            }
            ScriptOp::RawOp { opcode, args } => self.raw(path, *opcode, args),
            // The program's own check has already named a verb that doesn't exist.
            ScriptOp::Verb { name, .. } if !is_step(name) => Ok(Vec::new()),
            ScriptOp::Verb { name, .. } => Err(vec![problem(
                "UNKNOWN_SCRIPT_VERB",
                Some(&at("name")),
                format!("{name:?} isn't a step these scripts can take as a verb."),
                format!("Write a step script_verbs lists as {{\"op\": \"{name}\"}} instead."),
            )]),
        }
    }

    /// A command by number, only where every number in it can be checked. Written by its name.
    fn raw(&self, path: &str, opcode: u32, args: &[u8]) -> WorkspaceResult<Vec<Command>> {
        let refused = || {
            let message = format!("Raw command 0x{opcode:02X} can't be checked here.");
            let fix = "Use the matching structured step, or write it in the script by hand.";
            vec![problem("UNSUPPORTED_RAW_OP", Some(path), message, fix)]
        };
        let spec = u8::try_from(opcode).ok().and_then(lookup_opcode_spec);
        let name = spec.ok_or_else(refused)?.mnemonic;
        let song = |low: u8, high: u8, prefix: &str| {
            let symbols = self.source.symbols()?;
            let number = i64::from(u16::from_le_bytes([low, high]));
            let mut all = symbols.starting_with(prefix);
            let song = all.find(|song| symbols.number(song) == Some(number) && symbols.uses(song));
            song.map(String::from).ok_or_else(refused)
        };
        let args = match (name, args) {
            (
                "nop" | "nop1" | "end" | "return" | "waitse" | "waitfanfare" | "waitmessage"
                | "closemessage" | "lock" | "release" | "releaseall" | "faceplayer"
                | "waitbuttonpress",
                [],
            ) => Vec::new(),
            ("waitmovement", [0, 0]) => vec!["0".into()],
            ("delay", [low, high]) => vec![u16::from_le_bytes([*low, *high]).to_string()],
            ("yesnobox", [x, y]) => vec![x.to_string(), y.to_string()],
            ("playse", [low, high]) => vec![song(*low, *high, "SE_")?],
            ("playfanfare", [low, high]) => vec![song(*low, *high, "MUS_")?],
            ("playbgm", [low, high, keep @ (0 | 1)]) => {
                vec![song(*low, *high, "MUS_")?, keep.to_string()]
            }
            _ => return Err(refused()),
        };
        Ok(vec![(name.into(), args)])
    }

    fn condition(
        &self,
        condition: &BranchCondition,
        path: &str,
    ) -> WorkspaceResult<(&'static str, Vec<String>)> {
        use BranchCondition::*;
        let (name, var, value) = match condition {
            FlagSet { flag } => {
                return Ok((
                    "goto_if_set",
                    vec![self.symbol(path, flag, "flags", "FLAG_")?],
                ))
            }
            FlagClear { flag } => {
                return Ok((
                    "goto_if_unset",
                    vec![self.symbol(path, flag, "flags", "FLAG_")?],
                ))
            }
            VarEquals { var, value } => ("goto_if_eq", var, value),
            VarNotEquals { var, value } => ("goto_if_ne", var, value),
            VarLessThan { var, value } => ("goto_if_lt", var, value),
            VarGreaterOrEqual { var, value } => ("goto_if_ge", var, value),
        };
        if !(0..=0xFFFF).contains(value) {
            return Err(vec![out_of_range(path, "value", *value, 0, 0xFFFF)]);
        }
        Ok((
            name,
            vec![self.symbol(path, var, "vars", "VAR_")?, value.to_string()],
        ))
    }

    /// The player, a person's number on this map, or a name its scripts can use.
    fn actor(&self, path: &str, actor: &str) -> WorkspaceResult<String> {
        let symbols = self.source.symbols()?;
        if actor == "player" {
            let known = ["LOCALID_PLAYER", "OBJ_EVENT_ID_PLAYER"]
                .into_iter()
                .find(|n| symbols.uses(n));
            return Ok(known.map_or_else(|| "OBJ_EVENT_ID_PLAYER".into(), String::from));
        }
        let made = names_people(self.source)?;
        let names = local_ids(self.map)?;
        let place = names.iter().position(|n| n.as_deref() == Some(actor));
        let place = place.or_else(|| place_of(self.map, actor));
        // Ids are compared as text, so another spelling would slip past those checks.
        if let Some((id, index)) = place.zip(own_index(self.map, actor)) {
            if id.to_string() != index {
                let message = format!("{actor:?} isn't how an id is written.");
                let fix = format!("Write it as {}:{id}.", self.map.id);
                return Err(vec![problem("ACTOR_NOT_FOUND", Some(path), message, fix)]);
            }
        }
        if let Some((name, place)) = place.and_then(|at| Some((names.get(at)?, at))) {
            let name = name.as_deref().filter(|name| made && is_name(name));
            return Ok(name.map_or_else(|| (place + 1).to_string(), String::from));
        }
        let masked = mask_uses(&self.file.text);
        let commands = Commands::read(&self.file.path, &masked);
        let mut words = words(&masked);
        let named = symbols.uses(actor) || words.any(|(_, word)| word == actor);
        if is_label(actor) && actor.starts_with("LOCALID_") && named {
            if commands.number(symbols, actor).is_some() {
                return Ok(actor.into());
            }
            // It could be someone this bundle adds or deletes.
            let message = format!("The number {actor} stands for can't be worked out.");
            let fix = "Use the person's id or number instead.";
            return Err(vec![problem("ACTOR_NOT_FOUND", Some(path), message, fix)]);
        }
        let message = format!("Nobody on {} is {actor:?}.", self.map.id);
        let fix = format!(
            "Use player, a number from 1 to {}, or a person's local_id.",
            names.len()
        );
        Err(vec![problem("ACTOR_NOT_FOUND", Some(path), message, fix)])
    }

    fn steps(
        &self,
        path: &str,
        steps: &[MovementStep],
    ) -> WorkspaceResult<Vec<(&'static str, u16)>> {
        let total: u32 = steps.iter().map(|s| u32::from(s.count)).sum();
        if total == 0 || total > MOST_STEPS || steps.iter().any(|s| s.count == 0) {
            return Err(vec![out_of_range(
                path,
                "steps",
                total.into(),
                1,
                MOST_STEPS.into(),
            )]);
        }
        let mut all = Vec::new();
        for step in steps {
            let name = match step.direction {
                Direction::Down => "walk_down",
                Direction::Up => "walk_up",
                Direction::Left => "walk_left",
                Direction::Right => "walk_right",
            };
            if !self.moves.contains(name) {
                let message = format!("{MOVEMENTS} has no movement called {name}.");
                let fix = "Leave the movement out.";
                return Err(vec![problem(
                    "SCRIPT_COMMAND_MISSING",
                    Some(path),
                    message,
                    fix,
                )]);
            }
            all.push((name, step.count));
        }
        Ok(all)
    }

    fn warp(
        &self,
        path: &str,
        map_ref: &str,
        (x, y): (u16, u16),
        direction: Option<Direction>,
    ) -> WorkspaceResult<Vec<Command>> {
        let at = |field: &str| format!("{path}/{field}");
        let id = map_ref.strip_prefix("maps:").unwrap_or(map_ref);
        let Some(map) = self.source.map(id)? else {
            let mut unknown = map_id(self.source, "map_ref", id).err().unwrap_or_default();
            unknown
                .iter_mut()
                .for_each(|p| p.field_path = Some(at("map_ref")));
            return Err(unknown);
        };
        if direction.is_some() {
            let message = "This game's warp can't choose which way the player faces.";
            return Err(vec![problem(
                "UNSUPPORTED_OPERAND",
                Some(&at("direction")),
                message,
                "Leave direction out.",
            )]);
        }
        let (width, height) = self.source.map_size(map)?;
        for (name, place, side) in [("x", x, width), ("y", y, height)] {
            if i64::from(place) >= side {
                return Err(vec![out_of_range(
                    &at(name),
                    name,
                    place.into(),
                    0,
                    side - 1,
                )]);
            }
        }
        let mut args = vec![id.to_string()];
        // Older folders want a door number too, where 255 means "use the place".
        let needed: Vec<_> = self
            .macros
            .find("warp")
            .iter()
            .flat_map(|m| m.needed_args())
            .collect();
        if needed.len() == 4
            && needed
                .get(1)
                .is_some_and(|name| name.to_ascii_lowercase().contains("warp"))
        {
            args.push("255".into());
        }
        args.extend([x.to_string(), y.to_string()]);
        Ok(vec![("warp".into(), args), ("waitstate".into(), vec![])])
    }
}

/// Movements are made by `create_movement_action name, NUMBER`, not by a macro of their own.
fn movements(source: &Source<'_>) -> WorkspaceResult<BTreeSet<String>> {
    let masked = mask_asm(&source.read(MOVEMENTS)?);
    let made = masked
        .lines()
        .map(first_word)
        .filter(|(word, _)| *word == "create_movement_action");
    Ok(made
        .map(|(_, rest)| first_word(rest).0.to_string())
        .collect())
}

fn ends(ops: &[ScriptOp]) -> bool {
    match ops.last() {
        Some(ScriptOp::End | ScriptOp::Return | ScriptOp::Jump { .. }) => true,
        Some(ScriptOp::RawOp { opcode, .. }) => {
            let spec = u8::try_from(*opcode).ok().and_then(lookup_opcode_spec);
            spec.is_some_and(|s| s.terminates_block)
        }
        _ => false,
    }
}

pub(super) fn out_of_range(
    path: &str,
    name: &str,
    actual: i64,
    min: i64,
    max: i64,
) -> AuthoringDiagnostic {
    let message = format!("{name} must be from {min} to {max}, not {actual}.");
    let fix = format!("Use a number from {min} to {max}.");
    problem("CONSTRAINT_VIOLATION", Some(path), message, fix)
        .with("min", min)
        .with("max", max)
        .with("actual", actual)
}
