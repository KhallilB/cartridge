//! Who a script moves: a step names a person by record, and the game by their number on the map.

use std::collections::BTreeSet;

use crate::adapters::gen3::event_lists::*;
use crate::adapters::gen3::events::{parse_map_event_id, resolve_event_list};
use crate::adapters::gen3::map::MapTableConfig;
use crate::adapters::gen3::map_names::MapNames;
use crate::sdk::*;

type Place = (usize, usize);

struct Actor {
    path: String,
    place: Place,
    nth: usize,
    local_id: u8,
}

/// An id has a map in it. `actors:3` and `3` are numbers already.
fn is_record_id(actor: &str) -> bool {
    let is_number = |part: &str| part.parse::<usize>().is_ok();
    actor
        .split_once(':')
        .is_some_and(|(first, rest)| is_number(first) || rest.contains(':'))
}

fn find(rom: &[u8], maps: &MapTableConfig, id: &str) -> Option<(Place, usize, u8)> {
    let (bank, index, nth) = parse_map_event_id(&id.into(), maps).ok()?;
    let (_, people) = resolve_event_list(rom, maps, bank, index, &PEOPLE).ok()?;
    let [local_id, ..] = people.as_chunks::<OBJECT_EVENT_SIZE>().0.get(nth)?;
    Some(((bank, index), nth, *local_id))
}

/// Puts the number of everyone named by id in `program`, and returns who they are.
fn number_actors(
    rom: &[u8],
    maps: &MapTableConfig,
    program: &mut ScriptProgram,
) -> Result<Vec<Actor>, Vec<AuthoringDiagnostic>> {
    let (mut actors, mut problems) = (Vec::new(), Vec::new());
    for (b, block) in program.blocks.iter_mut().enumerate() {
        for (o, op) in block.ops.iter_mut().enumerate() {
            let ScriptOp::MoveActor { actor, .. } = op else {
                continue;
            };
            if !is_record_id(actor) {
                continue;
            }
            let path = format!("/blocks/{b}/ops/{o}/actor");
            if let Some((place, nth, local_id)) = find(rom, maps, actor) {
                *actor = format!("actors:{local_id}");
                actors.push(Actor {
                    path,
                    place,
                    nth,
                    local_id,
                });
            } else {
                problems.push(problem(
                    "INVALID_ENTITY_REF",
                    &path,
                    format!("There is no person {actor}"),
                    "Use the id of a person from entity_search with schema_id 'map_events', or a $ref to one in this bundle.",
                ));
            }
        }
    }
    if problems.is_empty() {
        Ok(actors)
    } else {
        Err(problems)
    }
}

/// `program` as the game keeps it, with everyone it moves given by their number.
pub(crate) fn with_numbers(
    rom: &[u8],
    maps: &MapTableConfig,
    program: &ScriptProgram,
) -> Result<ScriptProgram, Vec<AuthoringDiagnostic>> {
    let mut program = program.clone();
    number_actors(rom, maps, &mut program)?;
    Ok(program)
}

/// Warns of everyone moved by id whose number can be someone else's where the script runs.
pub(crate) fn warn_of_other_maps(
    rom: &[u8],
    maps: &MapTableConfig,
    names: &MapNames,
    script: &EntityId,
    program: &ScriptProgram,
) -> Result<Vec<AuthoringDiagnostic>, AdapterError> {
    let Ok(actors) = number_actors(rom, maps, &mut program.clone()) else {
        return Ok(Vec::new());
    };
    if actors.is_empty() {
        return Ok(Vec::new());
    }
    let mut uses = script_uses(rom, maps)?;
    uses.retain(|user| script_id(user.script) == script.as_str());
    let mut warnings = Vec::new();
    let mut seen = BTreeSet::new();
    for actor in actors {
        if !seen.insert((actor.place, actor.nth)) {
            continue;
        }
        let map = |(bank, index)| names.map_name(bank, index);
        let elsewhere = uses.iter().find(|user| user.place != actor.place);
        let number = actor.nth.saturating_add(1);
        let who = format!("{} {number} on {}", PEOPLE.one, map(actor.place));
        let there = format!("whoever has local_id {} there, or nobody", actor.local_id);
        let (code, message, fix) = match elsewhere {
            Some(other) => (
                "ACTOR_ON_ANOTHER_MAP",
                format!("This moves {who}, but the script runs on {}. It would move {there}", map(other.place)),
                "Let only people and triggers on that person's map run this script, or move someone on the map where it runs.",
            ),
            None if uses.is_empty() => (
                "ACTOR_MAP_UNKNOWN",
                format!("This moves {who}, but nothing on a map runs the script yet. On another map it would move {there}"),
                "Set the script of a person or trigger on that map to this one.",
            ),
            None => continue,
        };
        let mut warning = problem(code, &actor.path, message, fix);
        warning.severity = DiagnosticSeverity::Warning;
        warnings.push(warning);
    }
    Ok(warnings)
}
