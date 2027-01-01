//! Reads and edits pokeemerald, pokeemerald-expansion and pokefirered source folders (ADR-0011).

mod battle_anims;
mod budget;
mod c_macros;
mod c_scan;
mod c_table;
mod c_uses;
mod c_value;
mod commands;
mod constants;
mod edit;
mod event_calls;
mod event_edits;
mod event_uses;
mod event_words;
mod events;
mod json;
mod labels;
mod layout;
mod macro_calls;
mod macro_text;
mod macros;
mod made_names;
mod make_flags;
mod map_scripts;
mod maps;
mod moves;
mod moves_old;
mod numbers;
mod offsets;
mod old_blocks;
mod png_file;
mod problem;
mod run_ons;
mod script_files;
mod script_order;
mod script_write;
mod scripts;
mod source;
mod sprites;
mod sums;
mod symbols;
mod talked_to;
mod text;
mod trainer_party;
mod trainers;
mod values;
mod write_out;

use crate::sdk::*;
use layout::Layout;
use problem::problem;
use source::Source;

/// Stages file changes in a Gen 3 decompilation; the folder's own tools do all compiling.
#[derive(Debug, Clone, Copy, Default)]
pub struct DecompGen3Adapter;

impl SourceWorkspaceAdapter for DecompGen3Adapter {
    fn adapter_id(&self) -> &str {
        "decomp-gen3"
    }

    fn detect(&self, files: &dyn WorkspaceFiles) -> ProfileMatch {
        match Layout::detect(files) {
            Ok(layout) => ProfileMatch::Matched {
                profile_id: layout.flavor.id().into(),
                title: format!("{} source folder", layout.flavor.id()),
                capabilities: self.capabilities(files),
            },
            Err(reason) => ProfileMatch::DowngradedToLayer1 { reason },
        }
    }

    fn capabilities(&self, files: &dyn WorkspaceFiles) -> Vec<CapabilityDescriptor> {
        use CapabilityKind::*;
        let (readable, edits) = match Layout::detect(files) {
            Ok(layout) => (None, layout.why_read_only()),
            Err(reason) => (Some(reason.clone()), Some(reason)),
        };
        let descriptor = |kind, reason: &Option<String>| CapabilityDescriptor {
            kind,
            available: reason.is_none(),
            reason: reason.clone(),
        };
        let mut all = vec![descriptor(EntityRead, &readable)];
        all.extend(
            [
                EntityEdit,
                EntityCreate,
                EntityDelete,
                ScriptEdit,
                AssetImport,
            ]
            .map(|kind| descriptor(kind, &edits)),
        );
        all
    }

    fn schemas(&self, files: &dyn WorkspaceFiles) -> WorkspaceResult<Vec<EntitySchema>> {
        let source = Source::open(files)?;
        let can_edit = source.layout.missing.is_empty();
        let mut all = vec![maps::schema(can_edit)];
        all.extend(events::LISTS.iter().map(|list| list.schema(can_edit)));
        all.push(trainers::schema(&source, can_edit));
        all.push(scripts::schema(can_edit));
        all.push(sprites::schema(can_edit));
        all.push(moves::schema(&source, can_edit));
        all.push(battle_anims::schema(can_edit));
        Ok(all)
    }

    fn list_entities(
        &self,
        files: &dyn WorkspaceFiles,
        schema_id: &str,
    ) -> WorkspaceResult<Vec<EntitySummary>> {
        list_records(&Source::open(files)?, self.canonical_schema_id(schema_id))
    }

    fn read_entity(
        &self,
        files: &dyn WorkspaceFiles,
        schema_id: &str,
        id: &EntityId,
    ) -> WorkspaceResult<EntityRecord> {
        read_record(
            &Source::open(files)?,
            self.canonical_schema_id(schema_id),
            id,
        )
    }

    fn read_entities(
        &self,
        files: &dyn WorkspaceFiles,
        schema_id: &str,
    ) -> WorkspaceResult<Vec<EntityRecord>> {
        let source = Source::open(files)?;
        let schema_id = self.canonical_schema_id(schema_id);
        let all = match schema_id {
            "moves" => return moves::records(&source, None),
            other => list_records(&source, other)?.into_iter(),
        };
        if schema_id == "trainers" {
            return trainers::records(&source, all.map(|summary| summary.id.0).collect());
        }
        all.map(|summary| read_record(&source, schema_id, &summary.id))
            .collect()
    }

    fn canonical_field_name<'a>(&self, field: &'a str) -> &'a str {
        events::field_alias(field)
    }

    fn canonical_schema_id<'a>(&self, schema_id: &'a str) -> &'a str {
        if schema_id == "map_npcs" {
            "map_events"
        } else {
            schema_id
        }
    }

    fn stage_file_patches(
        &self,
        files: &dyn WorkspaceFiles,
        mutation: &AuthoringMutation,
    ) -> WorkspaceResult<StagedFiles> {
        let source = Source::open_to_edit(files)?;
        let schema_id = self.canonical_schema_id(mutation.schema_id());
        stage_records(&source, schema_id, mutation).map(|staged| source.noting(staged))
    }

    fn script_verbs(&self, files: &dyn WorkspaceFiles) -> Vec<ScriptVerbDescriptor> {
        match Layout::detect(files) {
            Ok(layout) => {
                let source = Source::open(files).ok();
                scripts::verbs(source.filter(|_| layout.missing.is_empty()).as_ref())
            }
            Err(_) => Vec::new(),
        }
    }

    fn stage_script(
        &self,
        files: &dyn WorkspaceFiles,
        schema_id: &str,
        id: Option<&EntityId>,
        program: &ScriptProgram,
    ) -> WorkspaceResult<StagedFiles> {
        let source = Source::open_to_edit(files)?;
        match schema_id {
            "map_scripts" => scripts::stage(&source, id, program).map(|s| source.noting(s)),
            "battle_anims" => battle_anims::stage(&source, id, program).map(|s| source.noting(s)),
            _ => Err(unknown_schema(schema_id)),
        }
    }

    fn step_records(
        &self,
        files: &dyn WorkspaceFiles,
        schema_id: &str,
        id: Option<&EntityId>,
        program: &ScriptProgram,
    ) -> WorkspaceResult<Vec<StepRecord>> {
        match schema_id {
            "map_scripts" => scripts::people(&Source::open(files)?, id, program),
            _ => Ok(Vec::new()),
        }
    }

    fn stage_asset(
        &self,
        files: &dyn WorkspaceFiles,
        schema_id: &str,
        id: Option<&EntityId>,
        spec: &AssetSpec,
    ) -> WorkspaceResult<StagedFiles> {
        let source = Source::open_to_edit(files)?;
        match schema_id {
            "overworld_sprites" => sprites::stage(&source, id, spec).map(|s| source.noting(s)),
            _ => Err(unknown_schema(schema_id)),
        }
    }
}

fn stage_records(
    source: &Source<'_>,
    schema_id: &str,
    mutation: &AuthoringMutation,
) -> WorkspaceResult<StagedFiles> {
    if let Some(list) = events::list_for(schema_id) {
        return event_edits::stage(source, list, mutation);
    }
    match (schema_id, mutation) {
        ("maps", AuthoringMutation::Update { id, changes, .. }) => {
            maps::update(source, id, changes)
        }
        ("trainers", AuthoringMutation::Update { id, changes, .. }) => {
            trainers::update(source, id, changes)
        }
        ("moves", AuthoringMutation::Update { id, changes, .. }) => {
            moves::update(source, id, changes)
        }
        ("moves", AuthoringMutation::Create { id, fields, .. }) => {
            moves::create(source, id.as_ref(), fields)
        }
        (
            "maps" | "trainers" | "map_scripts" | "overworld_sprites" | "moves" | "battle_anims",
            _,
        ) => Err(vec![AuthoringDiagnostic::unsupported_capability(
            mutation.required_capability(),
            schema_id,
        )]),
        _ => Err(unknown_schema(schema_id)),
    }
}

fn list_records(source: &Source<'_>, schema_id: &str) -> WorkspaceResult<Vec<EntitySummary>> {
    match schema_id {
        "maps" => maps::list(source),
        "trainers" => trainers::list(source),
        "map_scripts" => scripts::list(source),
        "overworld_sprites" => sprites::list(source),
        "moves" => moves::list(source),
        "battle_anims" => battle_anims::list(source),
        other => match events::list_for(other) {
            Some(list) => list.list(source),
            None => Err(unknown_schema(schema_id)),
        },
    }
}

fn read_record(
    source: &Source<'_>,
    schema_id: &str,
    id: &EntityId,
) -> WorkspaceResult<EntityRecord> {
    match schema_id {
        "maps" => maps::read(source, id),
        "trainers" => trainers::read(source, id),
        "map_scripts" => scripts::read(source, id),
        "overworld_sprites" => sprites::read(source, id),
        "moves" => moves::read(source, id),
        "battle_anims" => battle_anims::read(source, id),
        other => match events::list_for(other) {
            Some(list) => list.read(source, id),
            None => Err(unknown_schema(schema_id)),
        },
    }
}

fn unknown_schema(schema_id: &str) -> Vec<AuthoringDiagnostic> {
    vec![problem(
        "UNKNOWN_SCHEMA",
        Some("/schema_id"),
        format!("This folder has no kind of record called {schema_id:?}."),
        "Call authoring_capabilities to list them.",
    )]
}

#[cfg(test)]
pub(crate) mod tests;
