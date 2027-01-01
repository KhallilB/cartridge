//! Adds a walking person's picture by copying how one with the same sheet is set up.

use std::collections::BTreeMap;
use std::ops::Range;

use super::c_scan::{is_word, Built, CSource, TokenKind};
use super::c_table::{find_entry, statement, List, Table};
use super::c_uses;
use super::constants;
use super::edit::{indent_at, line_start, newline, Edits};
use super::numbers::parse_number;
use super::png_file;
use super::problem::{line_of, problem, unreadable, Details};
use super::source::{scan, whole_file, Source};
use super::symbols::{definition, Symbols};
use super::values::{cannot_place, field, names, read_only, unknown_entity};
use crate::adapters::gba_codec::encode_gba_asset;
use crate::sdk::*;

const PREFIX: &str = "OBJ_EVENT_GFX_";
const COUNT: &str = "NUM_OBJ_EVENT_GFX";
const CONSTANTS: &str = "include/constants/event_objects.h";
const PICTURES: &str = "src/data/object_events/object_event_graphics.h";
const FRAMES: &str = "src/data/object_events/object_event_pic_tables.h";
const INFO: &str = "src/data/object_events/object_event_graphics_info.h";
const POINTERS: &str = "src/data/object_events/object_event_graphics_info_pointers.h";
const MOVEMENT: &str = "src/event_object_movement.c";
const RULES: &[&str] = &["Makefile", "spritesheet_rules.mk", "graphics_file_rules.mk"];
const TEMPLATE: &str = "include/global.fieldmap.h";
const TAG: &str = "OBJ_EVENT_PAL_TAG_";
const OWN_PALETTE_SLOT: &str = "PALSLOT_NPC_SPECIAL";
/// Someone who stands and walks four ways, nine pictures in a row.
const WALKING: &str = "sAnimTable_Standard";

pub(super) fn schema(can_edit: bool) -> EntitySchema {
    let mut operations = vec![SchemaOperation::Read];
    operations.extend(can_edit.then_some(SchemaOperation::Create));
    EntitySchema {
        id: "overworld_sprites".into(),
        label: "Pictures of people".into(),
        fields: vec![read_only(field("graphics_id", "Name", names()))],
        operations,
        creation_template: None,
        members: None,
    }
}

pub(super) fn list(source: &Source<'_>) -> WorkspaceResult<Vec<EntitySummary>> {
    let changing = |name: &&str| !name.starts_with("OBJ_EVENT_GFX_VAR");
    let all = source.symbols()?.starting_with(PREFIX).filter(changing);
    let summary = |name: &str| EntitySummary {
        id: name.into(),
        label: name.into(),
    };
    Ok(all.map(summary).collect())
}

pub(super) fn read(source: &Source<'_>, id: &EntityId) -> WorkspaceResult<EntityRecord> {
    let known = list(source)?.iter().any(|s| s.id == *id);
    known
        .then(|| EntityRecord {
            schema_id: "overworld_sprites".into(),
            id: id.clone(),
            fields: [("graphics_id".to_string(), FieldValue::Text(id.0.clone()))].into(),
        })
        .ok_or_else(|| unknown_entity("overworld_sprites", id.as_str()))
}

pub(super) fn stage(
    source: &Source<'_>,
    id: Option<&EntityId>,
    spec: &AssetSpec,
) -> WorkspaceResult<StagedFiles> {
    let name = new_name(source, id);
    let asset = encode_gba_asset(spec);
    let (name, asset) = match (name, asset) {
        (Ok(name), Ok(asset)) => (name, asset),
        (name, asset) => {
            let problems = name.err().into_iter().chain(asset.err()).flatten();
            return Err(problems.collect());
        }
    };
    let texts = Texts::read(source)?;
    let files = Files::scan(&texts)?;
    let like = files.template(source, (asset.width, asset.height))?;
    let mut patches = files.copy(source, &like, &name)?;

    let mut added = constants::add(source, CONSTANTS, COUNT, &name.id)?;
    c_uses::add_numbered(source, &[PREFIX, TAG], &mut added.symbols)?;
    let unknown = has_room(source, &added.symbols, &name.id, added.number)?;
    let mut constants_text = added.text;
    let known = added.symbols;
    let tags = if texts.movement.contains(&format!("#define {}", like.tag)) {
        let text = patches
            .iter_mut()
            .find(|(path, _)| path == MOVEMENT)
            .map(|(_, text)| text);
        add_tag(MOVEMENT, text, (&like.tag, &name.tag), &known)
    } else {
        add_tag(
            CONSTANTS,
            Some(&mut constants_text),
            (&like.tag, &name.tag),
            &known,
        )
    };
    tags?;
    patches.push((CONSTANTS.into(), constants_text));

    let unwritable = || cannot_place(&like.picture);
    let palette = png_file::palette(&asset).ok_or_else(unwritable)?;
    patches.push((beside(&like.palette, &name.file, "pal"), palette));
    let mut patches: Vec<_> = patches
        .into_iter()
        .map(|(path, text)| whole_file(&path, text))
        .collect();
    patches.push(FilePatch {
        rel_path: beside(&like.picture, &name.file, "png"),
        expected_sha256: None,
        content: png_file::encode(&asset).ok_or_else(unwritable)?,
    });
    let new = patches
        .iter()
        .rev()
        .take(2)
        .find(|p| source.files.exists(&p.rel_path));
    if let Some(taken) = new {
        let message = format!("{} is already there.", taken.rel_path);
        return Err(vec![problem(
            "SPRITE_NAME_TAKEN",
            Some("/id"),
            message,
            "Use another name.",
        )]);
    }
    let message = "Everyone on a map with colours of their own shares one palette slot.";
    let fix = "Put only one such person on a map, or one may show in another's colours.";
    let shared = problem("SHARED_PALETTE_SLOT", None, message, fix);
    Ok(StagedFiles {
        resolved_id: name.id,
        patches,
        diagnostics: [Some(shared.severity(DiagnosticSeverity::Warning)), unknown]
            .into_iter()
            .flatten()
            .collect(),
    })
}

/// One new name in each of the forms the folder uses.
struct Name {
    /// `OBJ_EVENT_GFX_FEN_WARDEN`
    id: String,
    /// `FenWarden`
    code: String,
    /// `fen_warden`
    file: String,
    tag: String,
}

fn new_name(source: &Source<'_>, id: Option<&EntityId>) -> WorkspaceResult<Name> {
    let refuse = |code: &str, message: String| {
        let fix = "Give an id such as OBJ_EVENT_GFX_NEW_NAME that isn't used yet.";
        Err(vec![problem(code, Some("/id"), message, fix)])
    };
    let Some(id) = id.map(EntityId::as_str) else {
        return refuse("INVALID_ASSET_ID", "A new picture needs a name.".into());
    };
    let plain = |b: u8| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_';
    let name = id.strip_prefix(PREFIX).filter(|n| {
        n.len() <= 40
            && n.bytes().all(plain)
            && n.split('_').all(|w| !w.is_empty())
            && !n.starts_with("VAR")
    });
    let Some(name) = name else {
        return refuse(
            "INVALID_ASSET_ID",
            format!("{id:?} can't be a picture's name."),
        );
    };
    if source.symbols()?.may_have(id) {
        return refuse("SPRITE_NAME_TAKEN", format!("{id} is already a picture."));
    }
    Ok(Name {
        id: id.into(),
        code: title_case(name),
        file: name.to_ascii_lowercase(),
        tag: format!("{TAG}{name}"),
    })
}

/// `FEN_WARDEN` as `FenWarden`.
pub(super) fn title_case(name: &str) -> String {
    let title = |word: &str| {
        let (first, rest) = word.split_at_checked(1).unwrap_or((word, ""));
        first.to_string() + &rest.to_ascii_lowercase()
    };
    name.split('_').map(title).collect()
}

struct Texts {
    pictures: String,
    frames: String,
    info: String,
    pointers: String,
    movement: String,
}

impl Texts {
    fn read(source: &Source<'_>) -> WorkspaceResult<Self> {
        Ok(Self {
            pictures: source.read(PICTURES)?,
            frames: source.read(FRAMES)?,
            info: source.read(INFO)?,
            pointers: source.read(POINTERS)?,
            movement: source.read(MOVEMENT)?,
        })
    }
}

struct Files<'a> {
    pictures: CSource<'a>,
    frames: CSource<'a>,
    info: CSource<'a>,
    pointers: CSource<'a>,
    movement: CSource<'a>,
}

/// The person already here whose set-up is copied.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Like {
    info: String,
    frames: String,
    pixels: String,
    colours: String,
    tag: String,
    /// The PNG, and the palette's built file.
    picture: String,
    palette: String,
    frame: (String, String),
}

impl<'a> Files<'a> {
    fn scan(texts: &'a Texts) -> WorkspaceResult<Self> {
        Ok(Self {
            pictures: scan(PICTURES, &texts.pictures)?,
            frames: scan(FRAMES, &texts.frames)?,
            info: scan(INFO, &texts.info)?,
            pointers: scan(POINTERS, &texts.pointers)?,
            movement: scan(MOVEMENT, &texts.movement)?,
        })
    }

    fn template(&self, source: &Source<'_>, sheet: (u32, u32)) -> WorkspaceResult<Like> {
        let table = Table::find(&self.pointers, "gObjectEventGraphicsInfoPointers")?;
        let (mut found, mut sizes) = (Vec::<Like>::new(), std::collections::BTreeSet::new());
        // Following one person reads each of these files again.
        let all = [&self.pictures, &self.frames, &self.info, &self.movement];
        let letters = all.iter().map(|c| c.tokens.len()).sum();
        for entry in &table.list.entries {
            source.budget.start();
            if !source.budget.spend(letters) {
                let why = "there are too many people here to look for one like the new one";
                return Err(vec![unreadable(POINTERS, 1, why)]);
            }
            let Some(like) = self.follow(table.text(entry).trim_start_matches('&').trim()) else {
                continue;
            };
            let Some(size) = source
                .files
                .read(&like.picture)?
                .and_then(|png| png_file::size(&png))
            else {
                continue;
            };
            sizes.insert(format!("{} by {}", size.0, size.1));
            if size == sheet {
                found.push(like);
            }
        }
        let same_frame = found
            .windows(2)
            .all(|pair| matches!(pair, [a, b] if a.frame == b.frame));
        match found.into_iter().next() {
            Some(first) if same_frame => Ok(first),
            _ => {
                let sizes = sizes.into_iter().collect::<Vec<_>>().join(", ");
                let message = format!(
                    "No walking person here has one sheet of {} by {}.",
                    sheet.0, sheet.1
                );
                let fix = format!(
                    "Use a sheet of one of these sizes, laid out like the ones here: {sizes}."
                );
                Err(vec![problem(
                    "UNSUPPORTED_SPRITE_SHEET",
                    Some("/spec/input"),
                    message,
                    fix,
                )
                .with("sizes", sizes)])
            }
        }
    }

    /// `None` for anyone set up in a way that can't be copied.
    fn follow(&self, info: &str) -> Option<Like> {
        let table = Table::find(&self.info, info).ok()?;
        let value = |list: &List, key: &str| {
            let entry = find_entry(&self.info, list, key).ok()??;
            Some(self.info.text.get(entry.value.clone())?.to_string())
        };
        if value(&table.list, "anims")? != WALKING {
            return None;
        }
        let (frames, tag) = (
            value(&table.list, "images")?,
            value(&table.list, "paletteTag")?,
        );
        let pixels = only_name(&self.frames, &frames, "gObjectEventPic_")?;
        let picture = with_ending(&only_text(&self.pictures, &pixels)?, "4bpp", "png")?;
        let palettes = Table::find(&self.movement, "sObjectEventSpritePalettes").ok()?;
        let row = one_row(&palettes, &tag)?;
        let mut names = palettes
            .value_tokens(row)
            .iter()
            .map(|t| self.movement.str(t));
        let colours = names
            .find(|n| n.starts_with("gObjectEventPal_"))?
            .to_string();
        let palette = with_ending(&only_text(&self.pictures, &colours)?, "gbapal", "gbapal")?;
        Some(Like {
            info: info.into(),
            frame: (value(&table.list, "width")?, value(&table.list, "height")?),
            frames,
            pixels,
            colours,
            tag,
            picture,
            palette,
        })
    }

    fn copy(
        &self,
        source: &Source<'_>,
        like: &Like,
        name: &Name,
    ) -> WorkspaceResult<Vec<(String, String)>> {
        let code = &name.code;
        let (pixels, colours) = (
            format!("gObjectEventPic_{code}"),
            format!("gObjectEventPal_{code}"),
        );
        let (frames, info) = (
            format!("sPicTable_{code}"),
            format!("gObjectEventGraphicsInfo_{code}"),
        );

        let new = [&name.id, &name.tag, &pixels, &colours, &frames, &info];
        let new = new.map(String::as_str).into();
        if let Some((name, path)) = c_uses::first_taken(source, &new)? {
            return Err(vec![taken(&path, &name)]);
        }

        let mut pictures = Edits::default();
        let built = beside(&like.picture, &name.file, "4bpp");
        copy_after(
            &self.pictures,
            &mut pictures,
            &like.pixels,
            true,
            &[(&like.pixels, &pixels)],
            Some(&built),
        )?;
        let built = beside(&like.palette, &name.file, "gbapal");
        copy_after(
            &self.pictures,
            &mut pictures,
            &like.colours,
            true,
            &[(&like.colours, &colours)],
            Some(&built),
        )?;

        let mut frame_edits = Edits::default();
        let renamed = [
            (like.frames.as_str(), frames.as_str()),
            (&like.pixels, &pixels),
        ];
        copy_after(
            &self.frames,
            &mut frame_edits,
            &like.frames,
            true,
            &renamed,
            None,
        )?;

        let mut renamed = vec![
            (like.info.as_str(), info.as_str()),
            (&like.frames, &frames),
            (&like.tag, &name.tag),
        ];
        let table = Table::find(&self.info, &like.info)?;
        let slot = find_entry(&self.info, &table.list, "paletteSlot")?;
        let slot = slot.and_then(|slot| self.info.text.get(slot.value.clone()));
        if let Some(slot) = slot.filter(|slot| *slot != OWN_PALETTE_SLOT) {
            self.has_own_palette_slot(source)?;
            renamed.push((slot, OWN_PALETTE_SLOT));
        }
        let mut info_edits = Edits::default();
        copy_after(
            &self.info,
            &mut info_edits,
            &like.info,
            true,
            &renamed,
            None,
        )?;

        let mut pointers = Edits::default();
        copy_after(
            &self.pointers,
            &mut pointers,
            &like.info,
            false,
            &[(&like.info, &info)],
            None,
        )?;
        let table = Table::find(&self.pointers, "gObjectEventGraphicsInfoPointers")?;
        table.append(&mut pointers, &format!("[{}] = &{info}", name.id))?;

        let mut movement = Edits::default();
        let palettes = Table::find(&self.movement, "sObjectEventSpritePalettes")?;
        let row = one_row(&palettes, &like.tag).ok_or_else(|| cannot_place(MOVEMENT))?;
        let copied = copied(
            &self.movement,
            row.value.clone(),
            &[(&like.colours, &colours), (&like.tag, &name.tag)],
            None,
        );
        // The list ends with an empty row, so a new one goes before that and not last.
        let indent = indent_at(self.movement.text, row.start);
        movement.insert(
            row.start,
            format!("{copied},{}{indent}", newline(self.movement.text)),
        );

        let mut all = Vec::new();
        for (c, edits) in [
            (&self.pictures, pictures),
            (&self.frames, frame_edits),
            (&self.info, info_edits),
            (&self.pointers, pointers),
            (&self.movement, movement),
        ] {
            let text = edits.apply(c.text).ok_or_else(|| cannot_place(c.path))?;
            all.push((c.path.to_string(), text));
        }
        all.extend(copy_rule(source, &like.picture, &name.file)?);
        Ok(all)
    }

    /// The slot for someone with colours of their own; older FireRed folders may lack it.
    fn has_own_palette_slot(&self, source: &Source<'_>) -> WorkspaceResult<()> {
        let header = source
            .read_if_any("include/event_object_movement.h")?
            .unwrap_or_default();
        let header = CSource::scan("include/event_object_movement.h", &header).ok();
        let places = [header.as_ref(), Some(&self.movement)]
            .into_iter()
            .flatten();
        let named = places.filter_map(|c| c.mentions(OWN_PALETTE_SLOT)).min();
        let symbols = source.symbols()?;
        if symbols.uses(OWN_PALETTE_SLOT)
            || named
                .inspect(|b| symbols.found(OWN_PALETTE_SLOT, *b))
                .is_some()
        {
            return Ok(());
        }
        let why = format!(
            "{OWN_PALETTE_SLOT} isn't defined, so a person can't have colours of their own"
        );
        Err(vec![unreadable(MOVEMENT, 1, why)])
    }
}

/// The table row that names `tag`, when there is one and no `#if` around it.
fn one_row<'t>(table: &'t Table<'_, '_>, tag: &str) -> Option<&'t super::c_table::Entry> {
    let names = |e: &&super::c_table::Entry| {
        table
            .value_tokens(e)
            .iter()
            .any(|t| table.source.str(t) == tag)
    };
    let mut rows = table.list.entries.iter().filter(names);
    let row = rows.next()?;
    (rows.next().is_none() && row.is_plain_in(&table.list)).then_some(row)
}

/// The one name with this prefix in a definition.
fn only_name(c: &CSource<'_>, defined: &str, prefix: &str) -> Option<String> {
    let span = statement(c, defined, true).ok()?;
    let inside = c
        .tokens
        .iter()
        .filter(|t| t.span.start >= span.start && t.span.end <= span.end);
    let names: std::collections::BTreeSet<_> = inside
        .map(|t| c.str(t))
        .filter(|n| n.starts_with(prefix))
        .collect();
    names
        .iter()
        .next()
        .filter(|_| names.len() == 1)
        .map(|n| n.to_string())
}

/// The one quoted path in a definition.
fn only_text(c: &CSource<'_>, defined: &str) -> Option<String> {
    let span = statement(c, defined, true).ok()?;
    let inside = c
        .tokens
        .iter()
        .filter(|t| t.span.start >= span.start && t.span.end <= span.end);
    let mut texts = inside
        .filter(|t| t.kind == TokenKind::Text)
        .map(|t| c.str(t));
    let text = texts.next().filter(|_| texts.next().is_none())?;
    Some(text.trim_matches('"').to_string())
}

fn with_ending(path: &str, from: &str, to: &str) -> Option<String> {
    let stem = path.strip_suffix(from)?.strip_suffix('.')?;
    let safe = |b: u8| is_word(b) || matches!(b, b'/' | b'-');
    stem.bytes().all(safe).then(|| format!("{stem}.{to}"))
}

/// A new file in the same folder as `path`.
fn beside(path: &str, file: &str, ending: &str) -> String {
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    format!("{folder}/{file}.{ending}")
}

/// Part of a file with names swapped, and its one quoted path replaced.
fn copied(
    c: &CSource<'_>,
    span: Range<usize>,
    renamed: &[(&str, &str)],
    path: Option<&str>,
) -> String {
    let mut out = String::new();
    let mut at = span.start;
    for token in c
        .tokens
        .iter()
        .filter(|t| t.span.start >= span.start && t.span.end <= span.end)
    {
        let word = c.str(token);
        let new = match (token.kind, path) {
            (TokenKind::Text, Some(path)) => format!("\"{path}\""),
            _ => match renamed.iter().find(|(old, _)| *old == word) {
                Some((_, new)) => new.to_string(),
                None => continue,
            },
        };
        out.push_str(c.text.get(at..token.span.start).unwrap_or_default());
        out.push_str(&new);
        at = token.span.end;
    }
    out + c.text.get(at..span.end).unwrap_or_default()
}

fn copy_after(
    c: &CSource<'_>,
    edits: &mut Edits,
    declared: &str,
    defines: bool,
    renamed: &[(&str, &str)],
    path: Option<&str>,
) -> WorkspaceResult<()> {
    let span = statement(c, declared, defines)?;
    let nl = newline(c.text);
    let copy = copied(c, span.clone(), renamed, path);
    let gap = if copy.contains('\n') { nl } else { "" };
    edits.insert(span.end, format!("{nl}{gap}{copy}"));
    Ok(())
}

/// The build's rule for the template's tile order, when it has one of its own.
fn copy_rule(
    source: &Source<'_>,
    picture: &str,
    file: &str,
) -> WorkspaceResult<Option<(String, String)>> {
    let mut parts = picture.trim_end_matches(".png").rsplit('/');
    let (stem, folder) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    let target = format!("/{folder}/{stem}.4bpp");
    let (mut found, mut unclear, mut for_all) = (Vec::new(), None, false);
    let (all, surely_all) = makefiles(source, &target)?;
    for (path, text) in all {
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            match names_target(line, &target) {
                Some(true) => found.push((path.clone(), text.clone(), at)),
                Some(false) => unclear = Some((path.clone(), line_of(&text, at))),
                None => {}
            }
            for_all |= names_target(line, &format!("/{folder}/%.4bpp")) == Some(true);
            match names_new(line, folder, file) {
                Some(true) => return Err(vec![taken(&path, &format!("{file}.4bpp"))]),
                Some(false) => {
                    let why = format!("names {file}, which may be a rule for the new picture");
                    source.note(rules_not_checked(&path, line_of(&text, at), &why, file));
                }
                None => {}
            }
            at += line.len();
        }
    }
    let refuse = |path: &str, line, why: &str| Err(vec![unreadable(path, line, why)]);
    if let Some((path, line)) = unclear {
        return refuse(
            &path,
            line,
            "this names the picture's file with others, so its rule can't be copied",
        );
    }
    let [(path, text, at)] = found.as_slice() else {
        let twice = format!("{target} has more than one rule");
        return if found.is_empty() {
            if surely_all && !for_all {
                source.note(no_rule(&target));
            }
            Ok(None)
        } else {
            refuse(
                found.first().map_or(RULES[0], |(path, ..)| path.as_str()),
                1,
                &twice,
            )
        };
    };
    let (mut rule, mut goes_on) = (String::new(), true);
    for line in text.get(*at..).unwrap_or_default().split_inclusive('\n') {
        if !goes_on && !line.starts_with('\t') {
            break;
        }
        goes_on = line.trim_end_matches(['\r', '\n']).ends_with('\\');
        rule.push_str(line);
    }
    let rule = rule.replacen(&target, &format!("/{folder}/{file}.4bpp"), 1);
    if rule.contains(&format!("/{stem}.")) {
        return refuse(path, line_of(text, *at), "this rule can't be copied");
    }
    let nl = newline(text);
    let rule = if rule.ends_with('\n') {
        rule
    } else {
        rule + nl
    };
    let mut edits = Edits::default();
    edits.insert(*at, format!("{rule}{nl}"));
    let text = edits.apply(text).ok_or_else(|| cannot_place(path))?;
    Ok(Some((path.to_string(), text)))
}

/// Each makefile, with those that it or another one includes by a plain name, and whether
/// that is all of them.
fn makefiles(
    source: &Source<'_>,
    target: &str,
) -> WorkspaceResult<(BTreeMap<String, String>, bool)> {
    let (mut found, mut all) = (BTreeMap::new(), true);
    let made = target.rsplit('/').next().unwrap_or(target);
    let why = "includes files Cartridge can't work out, so it didn't check them for a rule that builds the picture";
    let roots = RULES.iter().map(|path| (path.to_string(), None));
    let mut next: Vec<(String, Option<(String, usize)>)> = roots.collect();
    while let Some((path, needed)) = next.pop() {
        if found.contains_key(&path) {
            continue;
        }
        let Some(text) = source.read_if_any(&path)? else {
            if let Some((from, line)) = needed {
                let why = format!(
                    "{path} is included here but can't be found, so its rules can't be checked"
                );
                return Err(vec![unreadable(&from, line, why)]);
            }
            continue;
        };
        for (line, needed, files) in includes(&text) {
            // A bracket can hold spaces, so its words aren't files of their own.
            if files.contains(['$', '*', '?', '[', '%']) {
                all = false;
                source.note(rules_not_checked(&path, line, why, made));
            }
            let at = needed.then(|| (path.clone(), line));
            let plain = outside_brackets(&files);
            let plain = plain
                .split_whitespace()
                .filter(|w| !w.contains(['$', '*', '?', '[', '%']));
            next.extend(plain.map(|word| (word.to_string(), at.clone())));
        }
        found.insert(path, text);
    }
    Ok((found, all))
}

/// The line of each include, whether the build needs it, and what it names.
fn includes(text: &str) -> Vec<(usize, bool, String)> {
    let mut found = Vec::new();
    let mut lines = text.lines().enumerate();
    while let Some((n, first)) = lines.next() {
        let mut line = first.to_string();
        while line.ends_with('\\') {
            line.pop();
            line.push(' ');
            line.push_str(lines.next().map_or("", |(_, more)| more));
        }
        let line = line.split('#').next().unwrap_or_default();
        let (word, files) = line
            .trim_start()
            .split_once(char::is_whitespace)
            .unwrap_or_default();
        if !line.starts_with('\t') && matches!(word, "include" | "-include" | "sinclude") {
            found.push((n + 1, word == "include", files.into()));
        }
    }
    found
}

/// The text with each `$(...)` or `${...}` left as a bare `$`.
fn outside_brackets(text: &str) -> String {
    let mut depth = 0_usize;
    let keep = |letter: &char| {
        let inside = depth > 0;
        match letter {
            '(' | '{' => depth += 1,
            ')' | '}' => depth = depth.saturating_sub(1),
            _ => return !inside,
        }
        false
    };
    text.chars().filter(keep).collect()
}

fn rules_not_checked(path: &str, line: usize, why: &str, made: &str) -> AuthoringDiagnostic {
    let message = format!("Line {line} of {path} {why}.");
    let fix = format!("Look there for a rule for {made}. The new picture needs one like the old picture's, and only one.");
    problem("BUILD_RULES_NOT_CHECKED", None, message, fix)
        .with("file", path)
        .with("line", line)
        .severity(DiagnosticSeverity::Warning)
}

fn no_rule(target: &str) -> AuthoringDiagnostic {
    let old = target.trim_start_matches('/');
    let message =
        format!("No build rule was found for {old}, the picture this one is set up like.");
    let fix = "Check how the build cuts that picture into tiles, and do the same for the new one.";
    problem("BUILD_RULES_NOT_CHECKED", None, message, fix)
        .with("file", old)
        .severity(DiagnosticSeverity::Warning)
}

fn taken(path: &str, name: &str) -> AuthoringDiagnostic {
    let message = format!("{path} already uses the name {name}.");
    let fix = "Use another name.";
    problem("SPRITE_NAME_TAKEN", Some("/id"), message, fix).with("file", path)
}

/// Whether a line of a makefile already says how the new picture's file is made.
/// `Some(false)` when it names it without saying which folder that is in.
fn names_new(line: &str, folder: &str, file: &str) -> Option<bool> {
    if line.starts_with('\t') {
        return None;
    }
    let line = line.split('#').next().unwrap_or_default();
    let mut found = None;
    for (at, _) in line.match_indices(file) {
        let before = line.get(..at).unwrap_or_default();
        let after = line.get(at + file.len()..).unwrap_or_default();
        let ends = after.strip_prefix(".4bpp").unwrap_or(after);
        if ends.starts_with(|c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/')) {
            continue;
        }
        if before.ends_with(&format!("/{folder}/")) {
            return Some(true);
        }
        let open =
            |c: char| c.is_whitespace() || matches!(c, ',' | '(' | '=' | '{' | ':' | ')' | '}');
        let in_some_folder = before.ends_with(")/") || before.ends_with("}/");
        if before.is_empty() || before.ends_with(open) || in_some_folder {
            found = Some(false);
        }
    }
    found
}

/// Whether a line of a makefile starts the rule for `target`, or names it among other things.
/// `None` when it says nothing about how `target` is made.
fn names_target(line: &str, target: &str) -> Option<bool> {
    if line.starts_with('\t') || line.trim_start().starts_with('#') {
        return None;
    }
    let rule = line
        .split_once(':')
        .filter(|(_, rest)| !rest.starts_with('='));
    let made = rule.map_or(line, |(made, _)| made).trim();
    let (_, after) = made.split_once(target)?;
    let whole = after
        .bytes()
        .next()
        .is_none_or(|b| !is_word(b) && b != b'.');
    whole.then(|| rule.is_some() && after.is_empty() && !made.contains(char::is_whitespace))
}

/// Gives the new palette the first free number after the template's. `known` has every other one.
fn add_tag(
    path: &str,
    text: Option<&mut String>,
    (like, tag): (&str, &str),
    known: &Symbols,
) -> WorkspaceResult<()> {
    let text = text.ok_or_else(|| cannot_place(path))?;
    let c = scan(path, text)?;
    let tags = c
        .tokens
        .iter()
        .filter(|t| t.kind == TokenKind::Directive && t.built != Built::Never);
    let tags: Vec<_> = tags
        .filter_map(|t| {
            let (name, value) = definition(&c, t)?;
            name.starts_with(TAG)
                .then_some((name, parse_number(&value), t))
        })
        .collect();
    let always = |name: &str| {
        let mut plain = tags.iter().filter(|(.., t)| t.conditions == 0);
        plain.find(|(n, ..)| *n == name)
    };
    let refuse = |why: &str| Err(vec![unreadable(path, 1, why)]);
    let Some((_, Some(number), beside)) = always(like) else {
        return refuse("the palette numbers here aren't plain numbers");
    };
    let used = known.starting_with(TAG).map(|name| known.numbers(name));
    let used = used.collect::<Option<Vec<_>>>();
    let Some(used) = used.filter(|_| known.unread_with(TAG).next().is_none()) else {
        return refuse("not every palette number can be worked out, so a new one may be taken");
    };
    let mut next = *number;
    let mut runs: Vec<_> = used.iter().flat_map(|numbers| numbers.runs()).collect();
    runs.sort_unstable();
    for (first, last) in runs {
        if (first..=last).contains(&next) {
            next = last.saturating_add(1);
        }
    }
    // The number for "no palette" ends the range.
    let none = always("OBJ_EVENT_PAL_TAG_NONE").and_then(|(_, n, _)| *n);
    if none.is_none_or(|none| next >= none) || known.has(tag) {
        return refuse("there is no free palette number");
    }
    let define = format!("#define {tag} 0x{next:X}{}", newline(text));
    let at = line_start(text, beside.span.start);
    text.insert_str(at, &define);
    Ok(())
}

/// A map stores the picture's number in one byte unless the folder has widened it.
fn has_room(
    source: &Source<'_>,
    after: &Symbols,
    id: &str,
    number: i64,
) -> WorkspaceResult<Option<AuthoringDiagnostic>> {
    let all: Vec<_> = after
        .starting_with(PREFIX)
        .map(|name| (name, after.numbers(name).and_then(|n| n.highest())))
        .chain(after.unread_with(PREFIX).map(|name| (name, None)))
        .collect();
    let mut taken = all.iter().map(|(name, _)| *name);
    let taken = taken.find(|name| *name != id && after.are_same(name, id) == Some(true));
    let highest = all.iter().filter_map(|(_, n)| *n).max().unwrap_or(number);
    let most = if stores_wide_numbers(source)? {
        0xFFFF
    } else {
        0xFF
    };
    if taken.is_none() && highest <= most {
        let unknown = all.iter().find(|(_, n)| n.is_none());
        return Ok(unknown.map(|(name, _)| {
            let message = format!("The number of {name} can't be worked out here, so it may be the new picture's too.");
            let fix = format!("Check that {name} isn't {number}.");
            problem("SPRITE_NUMBER_UNKNOWN", Some("/id"), message, fix)
                .with("symbol", *name)
                .severity(DiagnosticSeverity::Warning)
        }));
    }
    let message = match taken {
        Some(name) if after.number(name).is_some() && after.number(id).is_some() => {
            format!("The next picture number, {number}, already belongs to {name}.")
        }
        Some(name) => {
            format!("In some builds the new picture could get the same number as {name}.")
        }
        None => format!(
            "This folder has no picture numbers left; the highest would be {highest} of {most}."
        ),
    };
    let fix = "Use a picture already here, or give graphicsId more room in include/global.fieldmap.h first.";
    let fix = match taken {
        Some(name) => format!("Use a picture already here, or give {name} another number first."),
        None => fix.into(),
    };
    Err(vec![problem(
        "NO_SPRITE_NUMBERS_LEFT",
        Some("/id"),
        message,
        fix,
    )
    .with("max", most)])
}

fn stores_wide_numbers(source: &Source<'_>) -> WorkspaceResult<bool> {
    let text = source.read_if_any(TEMPLATE)?.unwrap_or_default();
    let c = scan(TEMPLATE, &text)?;
    let mut kinds = c.tokens.windows(2).filter_map(|pair| match pair {
        [kind, name] if c.str(name) == "graphicsId" => Some(c.str(kind)),
        _ => None,
    });
    let first = kinds.next();
    Ok(first == Some("u16") && kinds.all(|kind| kind == "u16"))
}
