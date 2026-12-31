//! Move animations: scripts in `data/battle_anim_scripts.s`, written from the steps listed here.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use super::c_scan::is_word;
use super::c_table::statement;
use super::c_uses;
use super::edit::{newline, Edits};
use super::labels::{
    after_define, asm_blocks, first_word, mask_asm, mask_uses, refuse_unclosed, Block, ScriptFile,
};
use super::layout::Flavor;
use super::macros::Macros;
use super::moves::{users, Patches, INFO};
use super::numbers::parse_number;
use super::old_blocks::{body, own_parts, run_ons, words, Words};
use super::problem::{keep, line_of, problem, unreadable, Details};
use super::script_write::{label_in_use, write, Content, NewBlock};
use super::scripts::{bad_label, check_block, is_label, label_of, out_of_range};
use super::source::{scan, Source};
use super::symbols::unknown_symbol;
use super::values::{field, names, read_only, unknown_entity};
use crate::sdk::*;

const SCRIPTS: &str = "data/battle_anim_scripts.s";
const EXTERNS: &str = "include/battle_anim_scripts.h";
const MACROS: &str = "asm/macros/battle_anim_script.inc";
const TABLE: &str = "gBattleAnims_Moves";
/// `gBattleAnimArgs` holds this many.
const MOST_VALUES: usize = 8;

#[derive(Debug, Clone, Copy)]
enum Arg {
    Symbol(&'static [&'static str]),
    Number(i64, i64),
    /// A number, or a name the folder defines or already uses in an animation.
    Value,
    /// Something an animation here already passes to the same step.
    Used,
    Shared,
}

struct Step {
    /// The verb, which is also the folder's command except for `call_shared`.
    name: &'static str,
    summary: &'static str,
    args: &'static [(&'static str, Arg)],
    /// Takes a list of values after its named ones.
    values: bool,
}

impl Step {
    fn command(&self) -> &'static str {
        match self.name {
            "call_shared" => "call",
            name => name,
        }
    }
}

const TAG: &[(&str, Arg)] = &[("tag", Arg::Symbol(&["ANIM_TAG_"]))];
const WHO: Arg = Arg::Symbol(&[
    "ANIM_ATTACKER",
    "ANIM_TARGET",
    "ANIM_ATK_PARTNER",
    "ANIM_DEF_PARTNER",
]);
const BATTLER: &[(&str, Arg)] = &[("battler", WHO)];
const SOUND: Arg = Arg::Symbol(&["SE_"]);
const ORDER: Arg = Arg::Number(0, 255);
const FRAMES: Arg = Arg::Number(0, 255);

const fn step(
    name: &'static str,
    summary: &'static str,
    args: &'static [(&'static str, Arg)],
) -> Step {
    Step {
        name,
        summary,
        args,
        values: false,
    }
}

const STEPS: &[Step] = &[
    step("loadspritegfx", "Load a picture before createsprite uses it", TAG),
    step("unloadspritegfx", "Free a loaded picture", TAG),
    Step {
        name: "createsprite",
        summary: "Show a sprite from a template other animations here use, with the same number of values",
        args: &[("template", Arg::Used), ("battler", WHO), ("priority", ORDER)],
        values: true,
    },
    Step {
        name: "createvisualtask",
        summary: "Start an effect other animations here use, with the same number of values",
        args: &[("task", Arg::Used), ("priority", ORDER)],
        values: true,
    },
    step("delay", "Wait some frames", &[("frames", FRAMES)]),
    step("waitforvisualfinish", "Wait until every sprite and effect is done", &[]),
    step("playsewithpan", "Play a sound", &[("sound", SOUND), ("pan", Arg::Value)]),
    step("waitplaysewithpan", "Play a sound after some frames", &[("sound", SOUND), ("pan", Arg::Value), ("frames", FRAMES)]),
    step("loopsewithpan", "Repeat a sound", &[("sound", SOUND), ("pan", Arg::Value), ("frames", FRAMES), ("times", Arg::Number(1, 255))]),
    step("monbg", "Draw a battler on the background, so sprites can blend with it", BATTLER),
    step("clearmonbg", "Undo monbg", BATTLER),
    step("splitbgprio", "Put a battler in front of the other", BATTLER),
    step("setalpha", "Blend sprites with what is behind them", &[("sprite", Arg::Number(0, 16)), ("behind", Arg::Number(0, 16))]),
    step("blendoff", "Undo setalpha", &[]),
    step("fadetobg", "Fade to another background", &[("background", Arg::Symbol(&["BG_"]))]),
    step("restorebg", "Fade back to the usual background", &[]),
    step("waitbgfadeout", "Wait until the old background is gone", &[]),
    step("waitbgfadein", "Wait until the new background is shown", &[]),
    step("invisible", "Hide a battler", BATTLER),
    step("visible", "Show a battler", BATTLER),
    step("call_shared", "Run a routine that is already in the animation file", &[("label", Arg::Shared)]),
];

/// Without a folder to write to, none can be used.
pub(super) fn verbs(source: Option<&Source<'_>>) -> Vec<ScriptVerbDescriptor> {
    let macros = source.and_then(|s| Macros::load(s, MACROS).ok());
    let has = |name: &str| macros.as_ref().is_some_and(|m| m.find(name).is_some());
    let mut all = descriptors();
    for (verb, step) in all.iter_mut().zip(STEPS) {
        verb.available = has(step.command());
    }
    all
}

fn descriptors() -> Vec<ScriptVerbDescriptor> {
    let describe = |arg: Arg| match arg {
        Arg::Symbol(prefixes) => format!("A name starting with {}", prefixes.join(" or ")),
        Arg::Number(min, max) => format!("{min} to {max}"),
        Arg::Value => "A number or a name the folder defines, as text".into(),
        Arg::Used => "A name an animation in this folder already passes to this step".into(),
        Arg::Shared => "A label in data/battle_anim_scripts.s".into(),
    };
    let param = |name: String, arg: Arg, required| ScriptParamDescriptor {
        name,
        param_type: match arg {
            Arg::Number(..) => ScriptParamType::Int,
            _ => ScriptParamType::Text,
        },
        required,
        description: Some(describe(arg)),
    };
    let verb = |step: &Step| {
        let mut params: Vec<_> = step
            .args
            .iter()
            .map(|(name, arg)| param((*name).into(), *arg, true))
            .collect();
        if step.values {
            params.extend((1..=MOST_VALUES).map(|n| param(format!("value{n}"), Arg::Value, false)));
        }
        ScriptVerbDescriptor {
            name: step.name.into(),
            summary: format!("Move animations: {}", step.summary),
            params,
            available: true,
        }
    };
    STEPS.iter().map(verb).collect()
}

pub(super) fn schema(can_edit: bool) -> EntitySchema {
    let mut operations = vec![SchemaOperation::Read];
    if can_edit {
        operations.extend([SchemaOperation::Create, SchemaOperation::Update]);
    }
    EntitySchema {
        id: "battle_anims".into(),
        label: "Move animations".into(),
        fields: vec![
            read_only(field("label", "Label", names())),
            read_only(field(
                "source",
                "Script",
                FieldType::Text { max_len: 65_536 },
            )),
        ],
        operations,
        creation_template: None,
        members: None,
    }
}

/// The animation file, read once.
pub(super) struct Anims {
    pub file: ScriptFile,
    /// The same text without its comments.
    masked: String,
    /// The same, but with each `#define`.
    uses: String,
}

impl Anims {
    pub fn load(source: &Source<'_>) -> WorkspaceResult<Self> {
        let text = source.read(SCRIPTS)?;
        refuse_unclosed(SCRIPTS, &text, false)?;
        let blocks = asm_blocks(&text);
        Ok(Self {
            masked: mask_asm(&text),
            uses: mask_uses(&text),
            file: ScriptFile {
                path: SCRIPTS.into(),
                text,
                blocks,
            },
        })
    }

    /// Refuses anything a move can't use as its animation.
    pub fn check(&self, source: &Source<'_>, field: &str, label: &str) -> WorkspaceResult<()> {
        if self.file.blocks.iter().any(|b| b.label == label) {
            self.check_steps(field, label)?;
            let externs = source.read_if_any(EXTERNS)?.unwrap_or_default();
            if source.layout.flavor != Flavor::Expansion {
                return Ok(());
            }
            if let Some(built) = scan(EXTERNS, &externs)?.mentions(label) {
                source.symbols()?.found(label, built);
                return Ok(());
            }
            let message = format!("{EXTERNS} doesn't declare {label}, so a move can't use it.");
            let fix = "Use one that is declared there, or make a new animation.";
            return Err(vec![problem(
                "ANIMATION_NOT_DECLARED",
                Some(field),
                message,
                fix,
            )]);
        }
        let labels = self.file.blocks.iter().map(|b| b.label.as_str());
        let mut found = unknown_symbol(field, label, &["an animation label"], labels);
        found.code = "SCRIPT_NOT_FOUND".into();
        found.message = format!("{SCRIPTS} has no label {label:?}.");
        Err(vec![found])
    }

    /// Refuses a list of data, which the game would run as if it were steps.
    fn check_steps(&self, field: &str, label: &str) -> WorkspaceResult<()> {
        let below = self.file.blocks.iter().skip_while(|b| b.label != label);
        // A label with nothing under it runs on into the next one.
        let mut bodies = below.map(|b| body(&self.masked, b));
        let runs = bodies.find(|text| !text.trim().is_empty());
        let is_data = |line: &str| first_word(line).0.starts_with('.');
        if runs.is_some_and(|text| !text.lines().any(is_data)) {
            return Ok(());
        }
        let message = format!("{label} is a list in {SCRIPTS}, not an animation.");
        let fix = "Use a label with animation steps under it.";
        Err(vec![problem("NOT_AN_ANIMATION", Some(field), message, fix)])
    }
}

pub(super) fn list(source: &Source<'_>) -> WorkspaceResult<Vec<EntitySummary>> {
    let anims = Anims::load(source)?;
    let mut labels: Vec<_> = if source.layout.flavor == Flavor::Expansion {
        let all = anims.file.blocks.iter().map(|b| b.label.clone());
        all.filter(|label| label.starts_with("gBattleAnimMove_"))
            .collect()
    } else {
        table(&anims.file)?
            .into_iter()
            .map(|row| row.label)
            .collect()
    };
    let mut seen = BTreeSet::new();
    labels.retain(|label| seen.insert(label.clone()));
    Ok(labels
        .into_iter()
        .map(|label| EntitySummary {
            id: EntityId(label.clone()),
            label,
        })
        .collect())
}

pub(super) fn read(source: &Source<'_>, id: &EntityId) -> WorkspaceResult<EntityRecord> {
    let file = Anims::load(source)?.file;
    let block = file.blocks.iter().find(|b| b.label == id.as_str());
    let block = block.ok_or_else(|| unknown_entity("battle_anims", id.as_str()))?;
    let text = file.text.get(block.span.clone()).unwrap_or_default();
    let fields = [("label", block.label.as_str()), ("source", text)];
    Ok(EntityRecord {
        schema_id: "battle_anims".into(),
        id: id.clone(),
        fields: fields
            .map(|(name, value)| (name.to_string(), FieldValue::Text(value.into())))
            .into(),
    })
}

/// One `.4byte Label` of the list that gives each move its animation.
#[derive(Debug, Clone)]
pub(super) struct Row {
    pub label: String,
    pub span: Range<usize>,
}

/// The older games' list. Anything but one plain `.4byte` a line can't be counted.
pub(super) fn table(file: &ScriptFile) -> WorkspaceResult<Vec<Row>> {
    let mut found = file.blocks.iter().filter(|b| b.label == TABLE);
    let (Some(block), None) = (found.next(), found.next()) else {
        return Err(vec![unreadable(
            &file.path,
            1,
            format!("{TABLE} isn't here exactly once"),
        )]);
    };
    let masked = mask_asm(&file.text);
    let mut at = block.span.start;
    let mut rows = Vec::new();
    for (n, line) in masked
        .get(block.span.clone())
        .unwrap_or_default()
        .split_inclusive('\n')
        .enumerate()
    {
        let start = at;
        at += line.len();
        let raw = file.text.get(start..at).unwrap_or_default();
        let (word, rest) = first_word(line);
        let label = rest.trim();
        let hidden = raw.trim_start().starts_with('#');
        match word {
            _ if n == 0 => continue,
            "" if !hidden && label.is_empty() => continue,
            // Padding before the next list.
            ".align" | ".balign" => continue,
            ".4byte" if !label.is_empty() && label.bytes().all(is_word) => {
                let from =
                    start + (line.len() - rest.len()) + (rest.len() - rest.trim_start().len());
                rows.push(Row {
                    label: label.into(),
                    span: from..from + label.len(),
                });
            }
            _ => {
                let why = "this line in the list of animations can't be counted";
                return Err(vec![unreadable(
                    &file.path,
                    line_of(&file.text, start),
                    why,
                )]);
            }
        }
    }
    Ok(rows)
}

pub(super) fn stage(
    source: &Source<'_>,
    id: Option<&EntityId>,
    program: &ScriptProgram,
) -> WorkspaceResult<StagedFiles> {
    let label = id.map(EntityId::as_str).unwrap_or_default();
    if !is_label(label) {
        return Err(vec![bad_label("/id", label)]);
    }
    let anims = Anims::load(source)?;
    let old = anims.file.blocks.iter().find(|b| b.label == label);
    let old = old.and_then(|b| anims.file.text.get(b.span.clone()));
    let is_data = |line: &str| first_word(line).0.starts_with('.');
    if old.is_some_and(|old| mask_asm(old).lines().any(is_data)) {
        return Err(vec![bad_label("/id", label)]);
    }
    if let Some((file, _)) = source.scripts()?.find(label) {
        return Err(vec![label_in_use(label, &file.path)]);
    }
    let mut problems = Vec::new();
    let macros = Macros::load(source, MACROS)?;
    let compile = Compile {
        source,
        anims: &anims,
        macros: &macros,
        used: used(&anims.file),
        label,
    };
    let mut blocks = compile.run(program, &mut problems);
    if !problems.is_empty() {
        return Err(problems);
    }
    // Only the expansion's C code names these labels.
    let is_expansion = source.layout.flavor == Flavor::Expansion;
    let after_label = old.and_then(|old| old.get(label.len()..));
    let shared = is_expansion || after_label.is_some_and(|rest| rest.starts_with("::"));
    if let Some(entry) = blocks.first_mut() {
        entry.shared = shared;
    }
    let externs = source.read_if_any(EXTERNS)?.unwrap_or_default();
    let c = scan(EXTERNS, &externs)?;
    let in_c = |label: &str| c.mentions(label).is_some();
    let run_ons = run_ons(&anims.file, &macros);
    let owned = own_parts(
        std::slice::from_ref(&anims.file),
        &anims.file,
        label,
        &run_ons,
        in_c,
    );
    for block in &blocks {
        let is_new = !anims.file.blocks.iter().any(|b| b.label == block.label);
        if is_new && words(&anims.uses).any(|(_, word)| word == block.label) {
            let message = format!("{SCRIPTS} already uses the name {}.", block.label);
            let fix = "Use another name.";
            problems.push(problem("SCRIPT_LABEL_IN_USE", Some("/id"), message, fix));
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let known = Words {
        commands: &macros,
        movements: &BTreeSet::new(),
    };
    let text = write(&anims.file, &blocks, &owned, &known, &run_ons)?;
    let mut patches = Patches::default();
    let mut whole = Edits::default();
    whole.replace(0..anims.file.text.len(), text);
    patches.add(SCRIPTS, &anims.file.text, whole)?;
    if is_expansion {
        declare(source, label, &mut patches)?;
    }
    Ok(StagedFiles {
        resolved_id: label.into(),
        patches: patches.0,
        diagnostics: shared_by(source, &anims, label, &owned, &macros)?,
    })
}

/// Warns when more than one move, another animation or C code runs the steps under this label.
fn shared_by(
    source: &Source<'_>,
    anims: &Anims,
    label: &str,
    owned: &BTreeSet<String>,
    macros: &Macros,
) -> WorkspaceResult<Vec<AuthoringDiagnostic>> {
    let blocks = &anims.file.blocks;
    let Some(at) = blocks.iter().position(|b| b.label == label) else {
        return Ok(Vec::new());
    };
    // Labels with nothing under them run on into this one.
    let above = blocks.iter().take(at).rev();
    let stacked = above.take_while(|b| body(&anims.masked, b).trim().is_empty());
    let mut names: BTreeSet<&str> = stacked.map(|b| b.label.as_str()).collect();
    names.insert(label);
    let run_ons = run_ons(&anims.file, macros).into;
    let runs_on = |b: &Block| {
        let mut into = run_ons.iter().filter(|(above, _)| *above == b.label);
        !names.contains(b.label.as_str()) && into.any(|(_, into)| names.contains(into))
    };
    let mut moves = 0;
    for name in &names {
        moves += users(source, anims, name)?;
    }
    let runs_it = |b: &&Block| {
        let mine = b.label == TABLE || owned.contains(&b.label);
        let named = || words(body(&anims.masked, b)).any(|(_, word)| names.contains(word));
        !mine && (runs_on(b) || named())
    };
    let mut defined = anims.uses.lines().filter_map(after_define);
    let defined = defined.any(|text| words(text).any(|(_, word)| names.contains(word)));
    let others = blocks.iter().filter(runs_it).count() + usize::from(defined);
    let mut in_c = c_uses::find(source, &names);
    // These moves are already counted, and a declaration runs nothing.
    in_c.files.retain(|path| path != INFO && path != EXTERNS);
    let mut notes = Vec::new();
    if in_c.incomplete {
        notes.push(c_uses::incomplete(label));
    }
    if moves < 2 && others == 0 && in_c.files.is_empty() {
        return Ok(notes);
    }
    let count = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
    let mut users = vec![count(moves, "move"), count(others, "other animation")];
    users.extend(in_c.files.iter().map(|path| format!("C code in {path}")));
    let message = format!(
        "{} run {label}, and all of them would look different.",
        users.join(" and ")
    );
    let fix = "Make a new animation if only one should change.";
    let shared = problem("SHARED_ANIMATION", Some("/id"), message, fix);
    let shared = shared.with("moves", moves).with("animations", others);
    notes.push(shared.severity(DiagnosticSeverity::Warning));
    Ok(notes)
}

/// Declares the label for C, after the last animation declared the same way.
fn declare(source: &Source<'_>, label: &str, patches: &mut Patches) -> WorkspaceResult<()> {
    let text = source.read(EXTERNS)?;
    let c = scan(EXTERNS, &text)?;
    if let Some(built) = c.mentions(label) {
        source.symbols()?.found(label, built);
        return Ok(());
    }
    let declared = c
        .tokens
        .iter()
        .filter(|t| c.str(t).starts_with("gBattleAnimMove_"));
    let last = declared
        .filter_map(|t| Some((c.str(t), statement(&c, c.str(t), false).ok()?)))
        .next_back();
    let plain = |name: &str| format!("extern const u8 {name}[];");
    let Some((_, span)) =
        last.filter(|(name, span)| text.get(span.clone()) == Some(plain(name).as_str()))
    else {
        return Err(vec![unreadable(
            EXTERNS,
            1,
            "no move's animation is declared here in a way Cartridge knows",
        )]);
    };
    let mut edits = Edits::default();
    edits.insert(span.end, format!("{}{}", newline(&text), plain(label)));
    patches.add(EXTERNS, &text, edits)
}

/// For each command, what it is given first and how many arguments that takes; and every name used.
#[derive(Default)]
struct Used {
    first: BTreeMap<(String, String), BTreeSet<usize>>,
    names: BTreeSet<String>,
}

fn used(file: &ScriptFile) -> Used {
    let mut all = Used::default();
    for line in mask_asm(&file.text).lines() {
        let (word, rest) = first_word(line);
        if word.is_empty() || word.starts_with('.') || rest.starts_with(':') {
            continue;
        }
        let args = arguments(rest);
        if let Some(first) = args.first() {
            all.first
                .entry((word.into(), (*first).into()))
                .or_default()
                .insert(args.len());
        }
        let is_name =
            |a: &&&str| a.bytes().all(is_word) && !a.starts_with(|c: char| c.is_ascii_digit());
        all.names
            .extend(args.iter().filter(is_name).map(|a| a.to_string()));
    }
    all
}

/// Split at each comma that isn't inside brackets, such as those in `RGB(1, 2, 3)`.
fn arguments(line: &str) -> Vec<&str> {
    let mut depth = 0_usize;
    let comma = |letter: char| {
        match letter {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        letter == ',' && depth == 0
    };
    let all = line.split(comma).map(str::trim);
    all.filter(|a| !a.is_empty()).collect()
}

/// Read as C would, so what is written means the number that was checked.
fn signed_number(text: &str) -> Option<i64> {
    match text.strip_prefix('-') {
        Some(size) => parse_number(size)?.checked_neg(),
        None => parse_number(text),
    }
}

struct Compile<'a, 'f> {
    source: &'a Source<'f>,
    anims: &'a Anims,
    macros: &'a Macros,
    used: Used,
    label: &'a str,
}

impl Compile<'_, '_> {
    /// The entry comes first.
    fn run(
        &self,
        program: &ScriptProgram,
        problems: &mut Vec<AuthoringDiagnostic>,
    ) -> Vec<NewBlock> {
        let checks = validate_script_program(program, &descriptors());
        if !checks.is_empty() {
            problems.extend(checks);
            return Vec::new();
        }
        let mut blocks = Vec::new();
        for (n, block) in program.blocks.iter().enumerate() {
            let label = label_of(self.label, program, &block.label);
            let last = block.ops.last();
            let ends = matches!(
                last,
                Some(ScriptOp::End | ScriptOp::Return | ScriptOp::Jump { .. })
            );
            check_block(n, block, &label, ends, problems);
            let mut commands = Vec::new();
            for (at, op) in block.ops.iter().enumerate() {
                let path = format!("/blocks/{n}/ops/{at}");
                let Some((name, args)) = keep(problems, self.op(program, op, &path)) else {
                    continue;
                };
                problems.extend(
                    self.macros
                        .check(&path, &name, args.len())
                        .err()
                        .map(|p| *p),
                );
                commands.push((name, args));
            }
            blocks.push(NewBlock {
                label,
                shared: false,
                content: Content::Commands(commands),
            });
        }
        blocks.sort_by_key(|b| b.label != self.label);
        blocks
    }

    fn op(
        &self,
        program: &ScriptProgram,
        op: &ScriptOp,
        path: &str,
    ) -> WorkspaceResult<(String, Vec<String>)> {
        let (name, args) = match op {
            ScriptOp::End => return Ok(("end".into(), Vec::new())),
            ScriptOp::Return => return Ok(("return".into(), Vec::new())),
            ScriptOp::Jump { target } => {
                return Ok(("goto".into(), vec![label_of(self.label, program, target)]))
            }
            ScriptOp::Call { target } => {
                return Ok(("call".into(), vec![label_of(self.label, program, target)]))
            }
            ScriptOp::Verb { name, args } => (name, args),
            ScriptOp::LockPlayer
            | ScriptOp::ReleasePlayer
            | ScriptOp::FacePlayer
            | ScriptOp::Message { .. }
            | ScriptOp::SetFlag { .. }
            | ScriptOp::ClearFlag { .. }
            | ScriptOp::BranchIf { .. }
            | ScriptOp::MoveActor { .. }
            | ScriptOp::Warp { .. }
            | ScriptOp::StartTrainerBattle { .. }
            | ScriptOp::StartWildEncounter { .. }
            | ScriptOp::RawOp { .. } => {
                let what = op.verb_name().unwrap_or("a raw command");
                let message = format!("{what} is for map scripts, not move animations.");
                let fix = "Use the actions script_verbs lists for move animations.";
                return Err(vec![problem("NOT_AN_ANIM_STEP", Some(path), message, fix)]);
            }
        };
        let step = STEPS.iter().find(|s| s.name == name);
        let step = step.ok_or_else(|| {
            vec![problem(
                "UNKNOWN_SCRIPT_VERB",
                Some(path),
                format!("There is no step {name}."),
                "Call script_verbs.",
            )]
        })?;
        let command = step.command();
        let (mut out, mut problems) = (Vec::new(), Vec::new());
        for (n, arg) in args.iter().enumerate() {
            let kind = step.args.get(n).map_or(Arg::Value, |(_, kind)| *kind);
            let at = format!("{path}/args/{n}");
            out.extend(keep(&mut problems, self.arg(command, kind, arg, &at)));
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        if step.values {
            self.count(command, &out, path)?;
        }
        Ok((command.into(), out))
    }

    fn arg(
        &self,
        command: &str,
        kind: Arg,
        value: &ScriptArgValue,
        at: &str,
    ) -> WorkspaceResult<String> {
        let mut text = match value {
            ScriptArgValue::Int(n) => n.to_string(),
            ScriptArgValue::Text(text) => text.clone(),
            other => {
                let message = format!("A {} can't be used here.", other.kind_name());
                return Err(vec![problem(
                    "TYPE_MISMATCH",
                    Some(at),
                    message,
                    "Send text or a whole number.",
                )]);
            }
        };
        match kind {
            Arg::Symbol(prefixes) => self.source.symbols()?.check(at, &text, prefixes)?,
            Arg::Number(min, max) => {
                let number = signed_number(&text);
                let Some(number) = number.filter(|n| (min..=max).contains(n)) else {
                    let sent = number.unwrap_or_default();
                    return Err(vec![out_of_range(at, "This number", sent, min, max)]);
                };
                text = number.to_string();
            }
            Arg::Value => {
                let number = signed_number(&text).filter(|n| (-0x8000..=0xFFFF).contains(n));
                let known = self.source.symbols()?.uses(&text) || self.used.names.contains(&text);
                if let Some(number) = number {
                    text = number.to_string();
                } else if !known {
                    let names = self.used.names.iter().map(String::as_str);
                    return Err(vec![unknown_symbol(
                        at,
                        &text,
                        &["a number or a known name"],
                        names,
                    )]);
                }
            }
            Arg::Used => {
                let same = |(c, first): &&(String, String)| c == command && *first == text;
                if !self.used.first.keys().any(|k| same(&k)) {
                    let all = self.used.first.keys().filter(|(c, _)| c == command);
                    return Err(self.unknown_part(at, &text, all.map(|(_, first)| first.as_str())));
                }
            }
            Arg::Shared => {
                let mut labels = self.anims.file.blocks.iter().map(|b| b.label.as_str());
                if !labels.clone().any(|label| label == text) {
                    return Err(self.unknown_part(at, &text, &mut labels));
                }
                self.anims.check_steps(at, &text)?;
            }
        }
        Ok(text)
    }

    /// A name no animation here uses may not exist, and a wrong one stops the build or the game.
    fn unknown_part<'n>(
        &self,
        at: &str,
        name: &str,
        known: impl Iterator<Item = &'n str>,
    ) -> Vec<AuthoringDiagnostic> {
        let mut found = unknown_symbol(at, name, &["one used here"], known);
        found.code = "UNKNOWN_ANIM_PART".into();
        found.message = format!("No animation in this folder uses {name:?} here.");
        vec![found]
    }

    /// A sprite or effect reads a fixed number of values, and would find old ones if some are missing.
    fn count(&self, command: &str, args: &[String], path: &str) -> WorkspaceResult<()> {
        let first = args.first().cloned().unwrap_or_default();
        let Some(counts) = self.used.first.get(&(command.to_string(), first.clone())) else {
            return Ok(());
        };
        if counts.contains(&args.len()) {
            return Ok(());
        }
        let wanted: Vec<_> = counts.iter().map(usize::to_string).collect();
        let message = format!(
            "{first} takes {} arguments here, not {}.",
            wanted.join(" or "),
            args.len()
        );
        let fix = format!("Look at how another animation uses {first}, and give the same values.");
        Err(vec![problem("ANIM_VALUE_COUNT", Some(path), message, fix)])
    }
}
