//! The records that the steps of a script link to.

use serde_json::Value;

use crate::runtime::authoring::{check_ref_kind, PlannedOperation};
use crate::sdk::{AuthoringDiagnostic, ScriptParamType, ScriptVerbDescriptor};

/// One value of a step that names a record.
pub(super) struct StepLink<'a> {
    /// Where it is in the program.
    pub(super) at: String,
    pub(super) target_schema: &'a str,
    pub(super) given: &'a Value,
}

fn items<'v>(value: &'v Value, name: &str) -> impl Iterator<Item = (usize, &'v Value)> {
    let list = value.get(name).and_then(Value::as_array);
    list.into_iter().flatten().enumerate()
}

/// `verbs` says what each part of a step links to.
pub(super) fn step_links<'a>(
    program: &'a Value,
    verbs: &'a [ScriptVerbDescriptor],
) -> Vec<StepLink<'a>> {
    let mut links = Vec::new();
    for (b, block) in items(program, "blocks") {
        for (o, step) in items(block, "ops") {
            let name = step.get("op").and_then(Value::as_str);
            let verb = verbs.iter().find(|verb| Some(&*verb.name) == name);
            for param in verb.map_or(&[][..], |verb| &verb.params) {
                if let (ScriptParamType::EntityRef { target_schema }, Some(given)) =
                    (&param.param_type, step.get(&param.name))
                {
                    links.push(StepLink {
                        at: format!("/blocks/{b}/ops/{o}/{}", param.name),
                        target_schema,
                        given,
                    });
                }
            }
        }
    }
    links
}

/// Refuses a `$ref` in a step that links to another kind, as its id could mean something there.
pub(super) fn check_step_links(
    planned: &[PlannedOperation],
    links: &[StepLink<'_>],
) -> Vec<AuthoringDiagnostic> {
    let checked = links.iter().filter_map(|link| {
        let target = link.given.get("$ref")?.as_str()?;
        check_ref_kind(planned, target, link.target_schema, &link.at).err()
    });
    checked.map(|problem| *problem).collect()
}
