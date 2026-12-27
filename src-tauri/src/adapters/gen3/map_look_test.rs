use std::collections::BTreeSet;

use super::*;
use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::adapters::gen3::events::tests::write_ptr;
use crate::adapters::gen3::events::LookConfig;
use crate::adapters::gen3::map_names::tests::{ship as named_ship, BYSTANDER, FIGHTER};
use crate::adapters::gen3::names::NameListConfig;
use crate::adapters::gen3::pictures::sprite_tests::{put_colours, put_sprite};
use crate::adapters::gen3::pictures::{ObjectSprites, PictureSetConfig};
use crate::adapters::gen3_engine::tests::retail_emerald;
use crate::adapters::gen3_engine::{Gen3Adapter, Gen3Profile, ProfileLoadError};
use Direction::{Down, Left, Right, Up};

pub(crate) const WIDTH: u16 = 8;
pub(crate) const HEIGHT: u16 = 4;
pub(crate) const EVENTS: usize = 0x0660;
pub(crate) const GRID: usize = 0x1300;
const DOORS_AT: usize = 0x1380;
const SIGNS_AT: usize = 0x13A0;
const STEP_TRIGGERS: usize = 0x13E0;
const SPRITE_LIST: usize = 0x1500;
const SPRITE_COLOURS: usize = 0x16C0;
const COMMON_SPRITE: usize = 0x1700;
pub(crate) const BYSTANDER_SPRITE: usize = 0x1800;

pub(crate) const RUNTIME_SPRITES_FROM: u8 = 100;
/// More than `RUNTIME_SPRITES_FROM`, so the list's end never decides who has a picture.
pub(crate) const SPRITE_COUNT: usize = 105;

pub(crate) const FIGHTS: u16 = 5;
pub(crate) const FIGHTS_ALL_WAYS: u16 = 6;
const PACES: u8 = 40;
pub(crate) const MAX_SIGHT: u16 = 4;

pub(crate) fn put16(rom: &mut [u8], at: usize, value: u16) {
    rom[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

/// The named ship, with 8 by 4 open squares, a door, a step trigger and four signs on 0:0.
/// Every sprite can be drawn. The fighter's is number 7, "Cook", and the bystander's is 3, "Diver".
pub(crate) fn ship() -> (Vec<u8>, Gen3Adapter) {
    let (mut rom, adapter) = named_ship();
    let mut profile = adapter.profile().clone();

    rom[0x0640] = WIDTH as u8;
    rom[0x0644] = HEIGHT as u8;
    write_ptr(&mut rom, 0x064C, GRID);
    for square in 0..usize::from(WIDTH * HEIGHT) {
        put16(&mut rom, GRID + square * 2, 0x0001);
    }
    for (person, x, y) in [(FIGHTER, 3, 2), (BYSTANDER, 5, 1)] {
        put16(&mut rom, person + 4, x);
        put16(&mut rom, person + 6, y);
    }
    set_sight(&mut rom, FIGHTS, 4, PACES);

    rom[EVENTS + 1] = 1;
    write_ptr(&mut rom, EVENTS + 8, DOORS_AT);
    rom[DOORS_AT..DOORS_AT + 8].copy_from_slice(&[7, 0, 3, 0, 0, 0, 1, 0]);
    rom[EVENTS + 2] = 1;
    write_ptr(&mut rom, EVENTS + 12, STEP_TRIGGERS);
    rom[STEP_TRIGGERS] = 1;
    rom[EVENTS + 3] = 4;
    write_ptr(&mut rom, EVENTS + 16, SIGNS_AT);
    // Kind 5 is one Cartridge doesn't know.
    for (i, kind) in [4u8, 7, 8, 5].into_iter().enumerate() {
        rom[SIGNS_AT + i * 12] = i as u8;
        rom[SIGNS_AT + i * 12 + 5] = kind;
    }

    let events = profile.tables.map_events.as_mut().expect("map events");
    events.sight_types = vec![FIGHTS, FIGHTS_ALL_WAYS];
    events.sight_all_ways_types = vec![FIGHTS_ALL_WAYS];
    events.max_sight = MAX_SIGHT;
    events.runtime_sprites_from = Some(RUNTIME_SPRITES_FROM);
    events.sprite_picture = Some("crew".into());
    events.sprite_names = Some("crew_looks".into());
    events.directions = vec![LookConfig {
        moves: vec![PACES, PACES + 1],
        look: vec![Up, Left],
    }];

    put_sprite(&mut rom, COMMON_SPRITE, 1);
    put_sprite(&mut rom, BYSTANDER_SPRITE, 1);
    put_colours(&mut rom, SPRITE_COLOURS, 1, SPRITE_COLOURS + 8);
    for sprite in 0..SPRITE_COUNT {
        write_ptr(&mut rom, SPRITE_LIST + sprite * 4, COMMON_SPRITE);
    }
    write_ptr(&mut rom, SPRITE_LIST + 3 * 4, BYSTANDER_SPRITE);
    let crew = PictureSetConfig::ObjectSprites(ObjectSprites {
        sprites: SPRITE_LIST,
        count: SPRITE_COUNT,
        palettes: SPRITE_COLOURS,
        palette_count: 1,
    });
    profile.picture_sets.insert("crew".into(), crew);
    let looks = ["A", "B", "C", "Diver", "D", "E", "F", "Cook"];
    let looks = NameListConfig {
        table: None,
        lookup: None,
        labels: Some(looks.map(String::from).to_vec()),
        title_case: false,
        zero_name: None,
        detail: None,
    };
    profile.name_lists.insert("crew_looks".into(), looks);

    let header = GbaPlatformAdapter::new().probe_header(&rom).expect("probe");
    profile.base_sha256 = header.sha256;
    let adapter = Gen3Adapter::from_profile(profile).expect("build adapter");
    (rom, adapter)
}

fn set_sight(rom: &mut [u8], trainer_type: u16, squares: u16, movement: u8) {
    rom[FIGHTER + 9] = movement;
    put16(rom, FIGHTER + 0x0C, trainer_type);
    put16(rom, FIGHTER + 0x0E, squares);
}

fn look(rom: &[u8], adapter: &Gen3Adapter) -> MapLook {
    let id = EntityId::from("0:0");
    adapter.map_look(rom, &id).expect("look at the map")
}

fn reach(trainer_type: u16, squares: u16, movement: u8) -> Option<Reach> {
    let (mut rom, adapter) = ship();
    set_sight(&mut rom, trainer_type, squares, movement);
    let marks = look(&rom, &adapter).marks;
    let fighter = marks.into_iter().find(|m| m.name == "NELL");
    fighter.expect("the fighter").reach
}

fn names(marks: &[MapMark]) -> Vec<&str> {
    marks.iter().map(|m| m.name.as_str()).collect()
}

pub(crate) fn changed(change: impl Fn(&mut Gen3Profile)) -> Result<Gen3Adapter, ProfileLoadError> {
    let mut profile = ship().1.profile().clone();
    change(&mut profile);
    Gen3Adapter::from_profile(profile)
}

const EVERYONE_AND_EVERYTHING: [&str; 6] = [
    "NELL",
    "Person 3",
    "Door",
    "Sign",
    "Hidden item",
    "Hidden room",
];

#[test]
fn ground_comes_from_the_collision_bits() {
    let (mut rom, adapter) = ship();
    // The bits around the two collision bits: tile number below, height above.
    for (square, word) in [0x0400, 0x0001, 0x0800, 0x0C00, 0x03FF, 0xF000]
        .into_iter()
        .enumerate()
    {
        put16(&mut rom, GRID + square * 2, word);
    }
    put16(&mut rom, GRID + usize::from(WIDTH) * 2 + 2, 0x0400);
    let look = look(&rom, &adapter);
    assert_eq!(look.name, "Deck One");
    assert_eq!((look.width, look.height), (WIDTH, HEIGHT));
    assert_eq!(look.rows, ["#.##....", ".#......", "........", "........"]);
}

#[test]
fn doors_say_where_they_lead_and_signs_cannot_be_edited() {
    let (rom, adapter) = ship();
    let marks = look(&rom, &adapter).marks;
    assert!(marks[2..].iter().all(|m| m.record.is_none()));
    let shown: Vec<_> = marks[2..]
        .iter()
        .map(|m| {
            let leads_to = m.leads_to.as_ref().map(EntityId::as_str);
            let note = m.note.as_deref().unwrap_or_default();
            (m.kind, (m.x, m.y), leads_to, note)
        })
        .collect();
    assert_eq!(
        shown,
        [
            (
                MarkKind::Door,
                (7, 3),
                Some("0:1"),
                "Goes to Hold (0:1). Doors can't be changed yet."
            ),
            (MarkKind::Sign, (0, 0), None, "Signs can't be changed yet."),
            (
                MarkKind::Item,
                (1, 0),
                None,
                "Hidden item. Can't be changed yet."
            ),
            (
                MarkKind::Sign,
                (2, 0),
                None,
                "Hidden room. Can't be changed yet."
            ),
        ]
    );
}

#[test]
fn a_door_the_game_picks_while_running_leads_nowhere_yet() {
    let (mut rom, adapter) = ship();
    // No such map in bank 0, then no such bank.
    for (index, bank) in [(3, 0), (200, 9)] {
        rom[DOORS_AT + 6] = index;
        rom[DOORS_AT + 7] = bank;
        let marks = look(&rom, &adapter).marks;
        let door = marks.iter().find(|m| m.kind == MarkKind::Door);
        let door = door.expect("the door stays");
        assert_eq!(door.leads_to, None);
        assert_eq!(door.note.as_deref(), Some("Doors can't be changed yet."));
    }
}

#[test]
fn step_triggers_are_left_out() {
    let (rom, adapter) = ship();
    // The list holds one at (1, 0), and signs of a kind Cartridge doesn't know go too.
    assert_eq!(names(&look(&rom, &adapter).marks), EVERYONE_AND_EVERYTHING);
}

#[test]
fn anything_outside_the_map_is_left_out() {
    let (base, adapter) = ship();
    for (name, place) in [
        ("NELL", FIGHTER + 4),
        ("Door", DOORS_AT),
        ("Sign", SIGNS_AT),
    ] {
        for (at, outside) in [(place, WIDTH), (place + 2, HEIGHT), (place, 0xFFFF)] {
            let mut rom = base.clone();
            put16(&mut rom, at, outside);
            let mut rest = EVERYONE_AND_EVERYTHING.to_vec();
            rest.retain(|n| *n != name);
            assert_eq!(names(&look(&rom, &adapter).marks), rest, "{name}");
        }
    }
}

#[test]
fn a_damaged_door_list_leaves_out_doors_only() {
    let (base, adapter) = ship();
    let missing = |edit: &dyn Fn(&mut Vec<u8>)| {
        let mut rom = base.clone();
        edit(&mut rom);
        let marks = look(&rom, &adapter).marks;
        let left = names(&marks);
        let mut all = EVERYONE_AND_EVERYTHING.to_vec();
        all.retain(|n| !left.contains(n));
        all
    };
    let end = base.len() - 4;
    assert_eq!(
        missing(&|rom| rom[EVENTS + 8..EVENTS + 12].fill(0)),
        ["Door"]
    );
    assert_eq!(missing(&|rom| write_ptr(rom, EVENTS + 8, end)), ["Door"]);
    assert_eq!(
        missing(&|rom| write_ptr(rom, EVENTS + 16, end)),
        ["Sign", "Hidden item", "Hidden room"]
    );

    // The check on the whole game reads the people list too, so damage there is refused.
    let mut rom = base.clone();
    write_ptr(&mut rom, EVENTS + 4, end);
    assert!(adapter.map_look(&rom, &EntityId::from("0:0")).is_err());
}

#[test]
fn a_fighter_looks_where_their_movement_says() {
    let sees = |squares| {
        Some(Reach {
            squares,
            directions: vec![Up, Left],
        })
    };
    assert_eq!(reach(FIGHTS, 4, PACES), sees(4));
    assert_eq!(reach(FIGHTS, 1, PACES + 1), sees(1));
}

#[test]
fn someone_who_sees_all_ways_ignores_movement() {
    for movement in [PACES, 0] {
        let sees = reach(FIGHTS_ALL_WAYS, 2, movement).expect("a reach");
        assert_eq!(sees.squares, 2);
        assert_eq!(sees.directions, [Up, Down, Left, Right]);
    }
}

#[test]
fn an_unlisted_movement_has_no_reach() {
    assert_eq!(reach(FIGHTS, 4, 0), None);
}

#[test]
fn someone_who_does_not_fight_has_no_reach() {
    for trainer_type in [0, 1, FIGHTS_ALL_WAYS + 1] {
        assert_eq!(reach(trainer_type, 4, PACES), None);
    }
}

#[test]
fn a_range_of_none_or_past_the_furthest_has_no_reach() {
    for trainer_type in [FIGHTS, FIGHTS_ALL_WAYS] {
        assert_eq!(reach(trainer_type, 0, PACES), None);
        assert_eq!(reach(trainer_type, MAX_SIGHT + 1, PACES), None);
    }
}

fn crew(id: u32, label: &str) -> Option<OutcomePicture> {
    Some(OutcomePicture {
        set: "crew".into(),
        id,
        label: label.into(),
        field: Some("graphics_id".into()),
    })
}

/// The fighter's picture and the bystander's, once everything else has none.
fn pictures(rom: &[u8], adapter: &Gen3Adapter) -> [Option<OutcomePicture>; 2] {
    let marks = look(rom, adapter).marks;
    assert_eq!(names(&marks), EVERYONE_AND_EVERYTHING);
    let mut pictures = marks.into_iter().map(|m| m.picture);
    let people = [(); 2].map(|()| pictures.next().flatten());
    assert!(pictures.all(|p| p.is_none()));
    people
}

#[test]
fn people_name_the_picture_of_their_sprite() {
    let (mut rom, adapter) = ship();
    let (fighter, bystander) = (crew(7, "Cook"), crew(3, "Diver"));
    assert_eq!(pictures(&rom, &adapter), [fighter, bystander.clone()]);
    assert!(adapter.picture(&rom, "crew", 7).is_ok());

    rom[FIGHTER + 1] = 8;
    let unnamed = crew(8, "8, Unknown");
    assert_eq!(pictures(&rom, &adapter), [unnamed, bystander]);

    let events =
        |p: &mut Gen3Profile| p.tables.map_events.as_mut().expect("events").sprite_names = None;
    let no_names = changed(events).expect("load");
    assert_eq!(pictures(&rom, &no_names), [crew(8, "8"), crew(3, "3")]);
}

#[test]
fn a_sprite_that_cannot_be_drawn_leaves_its_people_without_a_picture() {
    let (mut rom, adapter) = ship();
    put16(&mut rom, BYSTANDER_SPRITE + 2, 99);
    assert_eq!(pictures(&rom, &adapter), [crew(7, "Cook"), None]);
}

#[test]
fn a_sprite_set_that_is_missing_or_wrong_leaves_everyone_without_a_picture() {
    let (mut rom, adapter) = ship();
    let no_set = changed(|p| {
        p.picture_sets.remove("crew");
        let events = p.tables.map_events.as_mut().expect("events");
        events.sprite_picture = None;
    });
    assert_eq!(pictures(&rom, &no_set.expect("load")), [None, None]);

    // Nobody here uses the last sprite, but the list can't be the right one.
    rom[SPRITE_LIST + (SPRITE_COUNT - 1) * 4..][..4].fill(0);
    assert_eq!(pictures(&rom, &adapter), [None, None]);
}

#[test]
fn sprites_picked_while_running_have_no_picture() {
    let (mut rom, adapter) = ship();
    let mut fighter = |sprite: u8| {
        rom[FIGHTER + 1] = sprite;
        // The set itself can draw either one.
        assert!(adapter.picture(&rom, "crew", sprite.into()).is_ok());
        let [fighter, _] = pictures(&rom, &adapter);
        fighter
    };
    assert_eq!(fighter(RUNTIME_SPRITES_FROM - 1), crew(99, "99, Unknown"));
    assert_eq!(fighter(RUNTIME_SPRITES_FROM), None);
    assert_eq!(fighter(RUNTIME_SPRITES_FROM + 1), None);
}

#[test]
fn a_profile_that_misnames_the_sprites_is_refused() {
    let refused = |make: fn(&mut MapEventsConfig)| {
        changed(|p| make(p.tables.map_events.as_mut().expect("events"))).is_err()
    };
    assert!(refused(|e| e.sprite_picture = Some("nope".into())));
    assert!(refused(|e| e.sprite_names = Some("nope".into())));
}

#[test]
fn a_game_without_maps_says_so() {
    let (rom, _) = ship();
    let adapter = changed(|p| {
        p.tables.maps = None;
        p.tables.map_events = None;
    });
    let answer = adapter.expect("load").map_look(&rom, &"0:0".into());
    let Err(AdapterError::UnsupportedCapability { diagnostic, .. }) = answer else {
        panic!("expected a refusal, got {answer:?}");
    };
    assert_eq!(
        diagnostic.message,
        "Cartridge can't show maps for this game"
    );
}

#[test]
fn a_map_id_that_is_not_in_the_table_is_unknown() {
    let (rom, adapter) = ship();
    for id in ["0:3", "1:0", "0", ""] {
        let answer = adapter.map_look(&rom, &id.into());
        assert!(matches!(answer, Err(AdapterError::UnknownEntity { .. })));
    }
}

#[test]
fn a_profile_may_leave_out_names_and_sight() {
    let events: MapEventsConfig = toml::from_str(
        r#"
        label = "People"
        trainerbattle_opcode = 0x5C
        linked_trainer_schema = "trainers"
        fixed_opponent_battle_types = [0]
        max_script_scan_bytes = 64
        "#,
    )
    .expect("the keys from before");
    let adapter = changed(|p| {
        p.tables.map_events = Some(events.clone());
        p.tables.maps.as_mut().expect("maps").area_names = None;
    });
    let (rom, _) = ship();
    let look = look(&rom, &adapter.expect("load"));
    assert_eq!(look.name, "Map 0:0");
    assert_eq!(names(&look.marks), EVERYONE_AND_EVERYTHING);
    assert_eq!(look.marks[0].reach, None);
}

#[test]
fn a_person_links_to_their_record_and_their_fight() {
    let (rom, adapter) = ship();
    let marks = look(&rom, &adapter).marks;
    let [fighter, bystander, ..] = &marks[..] else {
        panic!("expected two people, got {marks:?}");
    };
    assert_eq!(
        (fighter.kind, bystander.kind),
        (MarkKind::Person, MarkKind::Person)
    );
    assert_eq!((&*fighter.name, &*bystander.name), ("NELL", "Person 3"));
    assert_eq!((fighter.x, fighter.y), (3, 2));
    let record = |schema_id: &str, id: &str| {
        Some(RecordRef {
            schema_id: schema_id.into(),
            id: id.into(),
        })
    };
    assert_eq!(fighter.record, record("map_events", "0:0:0"));
    assert_eq!(fighter.linked, record("trainers", "1"));
    assert_eq!(bystander.record, record("map_events", "0:0:1"));
    assert_eq!(bystander.linked, None);
}

#[test]
fn a_profile_with_a_mistake_about_sight_is_refused() {
    assert!(changed(|_| {}).is_ok());
    let refused = |make: &dyn Fn(&mut MapEventsConfig)| {
        changed(|p| make(p.tables.map_events.as_mut().expect("events"))).is_err()
    };
    assert!(refused(&|e| e.directions[0].look.clear()));
    assert!(refused(&|e| e.directions.push(e.directions[0].clone())));
    // Seeing every way without fighting on sight, then sight with no limit.
    assert!(refused(&|e| e.sight_types = vec![FIGHTS]));
    assert!(refused(&|e| e.max_sight = 0));
}

#[test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
fn every_retail_map_can_be_looked_at() {
    let (rom, adapter) = retail_emerald();
    let tables = &adapter.profile().tables;
    let maps = tables.maps.as_ref().expect("maps");
    let sight_types = &tables.map_events.as_ref().expect("events").sight_types;
    let runtime_sprites_from = tables
        .map_events
        .as_ref()
        .and_then(|e| e.runtime_sprites_from);
    let runtime_sprites_from = runtime_sprites_from.expect("runtime sprites");
    let (mut people, mut left_out, mut on_watch, mut with_reach) = (0, 0, 0, 0);
    let (mut fixed_look, mut with_picture) = (0, 0);
    let mut kinds = BTreeSet::new();
    for (bank, index) in maps.places() {
        let id = format!("{bank}:{index}");
        let look = adapter.map_look(&rom, &id.as_str().into()).expect(&id);
        let is_wide = |row: &String| row.len() == usize::from(look.width);
        assert_eq!(look.rows.len(), usize::from(look.height), "{id}");
        assert!(look.rows.iter().all(is_wide), "{id}");
        kinds.extend(look.marks.iter().map(|m| format!("{:?}", m.kind)));

        let (_, stored) = resolve_object_events(&rom, maps, bank, index).expect(&id);
        let stored = stored.as_chunks::<OBJECT_EVENT_SIZE>().0;
        let number = |person: &[u8], at| u16_at(person, at).expect("number");
        // A map can share a bigger map's people, who then stand outside it.
        let on_map = |p: &&[u8; OBJECT_EVENT_SIZE]| {
            number(*p, 4) < look.width && number(*p, 6) < look.height
        };
        let inside: Vec<_> = stored.iter().filter(on_map).collect();
        let marks = look.marks.iter().filter(|m| m.kind == MarkKind::Person);
        let marks: Vec<_> = marks.collect();
        assert_eq!(marks.len(), inside.len(), "{id} lost someone");
        people += inside.len();
        left_out += stored.len() - inside.len();
        for (person, mark) in inside.into_iter().zip(marks) {
            if sight_types.contains(&number(person, 0x0C)) && number(person, 0x0E) > 0 {
                on_watch += 1;
                with_reach += usize::from(mark.reach.is_some());
            }
            if person[1] < runtime_sprites_from {
                fixed_look += 1;
                with_picture += usize::from(mark.picture.is_some());
            } else {
                assert_eq!(mark.picture, None, "{id}");
            }
        }
    }
    println!(
        "{people} people, {left_out} left out, {on_watch} on watch, {with_reach} with a reach"
    );
    println!("{fixed_look} with a sprite of their own, {with_picture} with a picture");
    assert_eq!(kinds.len(), 4, "every kind of mark should turn up");
    assert!(left_out * 20 < people + left_out, "too many left out");
    assert!(on_watch > 0 && with_reach * 20 >= on_watch * 19);
    assert!(fixed_look > 0 && with_picture * 20 >= fixed_look * 19);
}
