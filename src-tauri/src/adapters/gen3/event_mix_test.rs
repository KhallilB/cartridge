//! Many changes one after another, in an order nobody chose. The seeds are fixed.

use std::collections::BTreeMap;

use serde_json::json;

use crate::adapters::gen3::event_lists_test::{program, Game, SECOND_LISTS};
use crate::sdk::*;

const SEEDS: u64 = 40;
const STEPS: usize = 40;
/// Room in the practice game that nothing uses.
const SIGN: usize = 0x2140;

struct Dice(u64);

impl Dice {
    /// A number below `sides`.
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }

    fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.roll(from.len())]
    }

    fn number(&mut self, sides: usize) -> FieldValue {
        FieldValue::U16(self.roll(sides) as u16)
    }
}

/// A script as it was added.
struct Added {
    id: String,
    at: usize,
    bytes: Vec<u8>,
}

type Patches = Result<Vec<BytePatch>, String>;

fn unless_refused(diagnostics: &[AuthoringDiagnostic], patches: Vec<BytePatch>) -> Patches {
    let error = diagnostics
        .iter()
        .find(|d| d.severity == DiagnosticSeverity::Error);
    error.map_or(Ok(patches), |d| Err(d.code.clone()))
}

fn change_a_record(game: &Game, dice: &mut Dice, scripts: &[Added]) -> (&'static str, Patches) {
    let map = *dice.pick(&["0:0", "0:1", "0:2", "1:0", "1:1"]);
    let schema = *dice.pick(&["map_events", "map_warps", "map_triggers"]);
    let id: EntityId = format!("{map}:{}", dice.roll(3)).as_str().into();
    let mut fields = BTreeMap::from([("x".to_owned(), dice.number(4))]);
    if schema != "map_warps" && !scripts.is_empty() {
        let script = dice.pick(scripts).id.clone();
        fields.insert("script".into(), FieldValue::EntityRef(script));
    }
    let schema_id = schema.to_owned();
    let (what, mutation) = match dice.roll(4) {
        0 => ("remove", AuthoringMutation::Delete { schema_id, id }),
        1 => (
            "change",
            AuthoringMutation::Update {
                schema_id,
                id,
                changes: fields,
            },
        ),
        _ => {
            fields.insert("map_id".into(), FieldValue::Text(map.into()));
            fields.insert("y".into(), dice.number(3));
            if schema == "map_warps" {
                fields.insert("dest_map".into(), FieldValue::EntityRef("0:0".into()));
                fields.insert("dest_warp".into(), FieldValue::U8(0));
            }
            if schema == "map_triggers" {
                fields.insert("var".into(), FieldValue::U16(0x4001));
            }
            let id = None;
            let add = AuthoringMutation::Create {
                schema_id,
                id,
                fields,
            };
            ("add", add)
        }
    };
    let staged = game
        .adapter
        .stage_authoring_mutation(&game.rom, &mutation, Some(game.original()));
    let patches = staged
        .map_err(|e| e.to_string())
        .and_then(|staged| unless_refused(&staged.diagnostics, staged.patches));
    (what, patches)
}

fn add_a_script(game: &Game, dice: &mut Dice, scripts: &mut Vec<Added>) -> Patches {
    let program = program(json!([
        {"op": "message", "text": "HELLO ".repeat(dice.roll(12) + 1)},
        {"op": "move_actor", "actor": "actors:1", "steps": [{"direction": "up", "count": 2}]},
        {"op": "end"}
    ]));
    let original = Some(game.original());
    let staged = game
        .adapter
        .stage_script(&game.rom, "map_scripts", None, &program, original)
        .expect("a script or a reason");
    let patches = unless_refused(&staged.diagnostics, staged.patches)?;
    scripts.push(Added {
        id: staged.resolved_id,
        at: patches[0].offset,
        bytes: patches[0].bytes.clone(),
    });
    Ok(patches)
}

fn grow_a_party(game: &Game, dice: &mut Dice) -> Patches {
    let mut order = vec![FieldValue::U8(0)];
    order.resize(dice.roll(5) + 2, FieldValue::U8(255));
    let edit = StagedEdit {
        schema_id: "trainers".into(),
        id: (dice.roll(2) + 1).to_string().as_str().into(),
        changes: BTreeMap::from([("party_order".into(), FieldValue::List(order))]),
    };
    let staged = game
        .adapter
        .stage_edit_with_base(&game.rom, &edit, Some(game.original()));
    staged.map_err(|e| e.to_string())
}

fn draw_a_person(game: &Game, dice: &mut Dice) -> Patches {
    let shade = dice.roll(200) as u8;
    let spec = AssetSpec {
        input: AssetInput::Rgba {
            width: 16,
            height: 32,
            bytes: [shade, 0, 0, 255].repeat(16 * 32),
        },
        palette_mode: PaletteMode::Quantize,
        vram_safe_lz77: true,
    };
    let id: EntityId = dice.roll(3).to_string().as_str().into();
    let original = Some(game.original());
    let staged = game
        .adapter
        .stage_asset(&game.rom, "map_people", Some(&id), &spec, original)
        .map_err(|e| e.to_string())?;
    unless_refused(&staged.diagnostics, staged.patches)
}

/// The practice game, with one sign on `0:1`.
fn game_with_a_sign() -> Game {
    let mut sign = Game::new();
    sign.point(SECOND_LISTS[3].0 .1, SIGN);
    Game::with(|rom, _| {
        let ((count_at, pointer_at), _) = SECOND_LISTS[3];
        rom[count_at] = 1;
        rom[pointer_at..pointer_at + 4].copy_from_slice(&sign.rom[pointer_at..pointer_at + 4]);
    })
}

/// Signs can't be added yet, so another tool takes this one away, or back, and changes its script.
fn change_the_sign(game: &mut Game, dice: &mut Dice, scripts: &[Added]) {
    game.rom[SECOND_LISTS[3].0 .0] = dice.roll(2) as u8;
    if !scripts.is_empty() {
        game.point(SIGN + 8, dice.pick(scripts).at);
    }
}

#[test]
fn any_mix_of_changes_opens_again_and_overwrites_no_script() {
    let mut worked = BTreeMap::<_, usize>::new();
    for seed in 1..=SEEDS {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut game = game_with_a_sign();
        let mut scripts = Vec::new();
        for step in 0..STEPS {
            let (what, patches) = match dice.roll(9) {
                0 => ("script", add_a_script(&game, &mut dice, &mut scripts)),
                1 => ("party", grow_a_party(&game, &mut dice)),
                2 => ("picture", draw_a_person(&game, &mut dice)),
                3 => {
                    change_the_sign(&mut game, &mut dice, &scripts);
                    ("sign", Ok(Vec::new()))
                }
                _ => change_a_record(&game, &mut dice, &scripts),
            };
            let Ok(patches) = patches else {
                continue;
            };
            game.save(&patches);
            *worked.entry(what).or_insert(0) += 1;
            assert!(game.is_known(), "seed {seed}, step {step}: {what}");
            for Added { id, at, bytes } in &scripts {
                let now = &game.rom[*at..at + bytes.len()];
                assert_eq!(now, bytes, "seed {seed}, step {step}: {what} changed {id}");
            }
        }
    }
    let every = [
        "add", "change", "party", "picture", "remove", "script", "sign",
    ];
    assert!(worked.keys().eq(&every), "{worked:?}");
}
