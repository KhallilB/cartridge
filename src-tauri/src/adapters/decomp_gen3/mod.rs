//! Reads and edits pokeemerald, pokeemerald-expansion and pokefirered source folders (ADR-0011).

mod c_scan;
mod edit;
mod json;
mod layout;
mod maps;
mod problem;
mod source;
mod symbols;
mod values;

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
        vec![
            descriptor(EntityRead, &readable),
            descriptor(EntityEdit, &edits),
        ]
    }

    fn schemas(&self, files: &dyn WorkspaceFiles) -> WorkspaceResult<Vec<EntitySchema>> {
        let source = Source::open(files)?;
        let can_edit = source.layout.missing.is_empty();
        Ok(vec![maps::schema(can_edit)])
    }

    fn list_entities(
        &self,
        files: &dyn WorkspaceFiles,
        schema_id: &str,
    ) -> WorkspaceResult<Vec<EntitySummary>> {
        list_records(&Source::open(files)?, schema_id)
    }

    fn read_entity(
        &self,
        files: &dyn WorkspaceFiles,
        schema_id: &str,
        id: &EntityId,
    ) -> WorkspaceResult<EntityRecord> {
        read_record(&Source::open(files)?, schema_id, id)
    }

    fn stage_file_patches(
        &self,
        files: &dyn WorkspaceFiles,
        mutation: &AuthoringMutation,
    ) -> WorkspaceResult<StagedFiles> {
        let source = Source::open_to_edit(files)?;
        stage_records(&source, mutation.schema_id(), mutation).map(|staged| source.noting(staged))
    }
}

fn stage_records(
    source: &Source<'_>,
    schema_id: &str,
    mutation: &AuthoringMutation,
) -> WorkspaceResult<StagedFiles> {
    match (schema_id, mutation) {
        ("maps", AuthoringMutation::Update { id, changes, .. }) => {
            maps::update(source, id, changes)
        }
        ("maps", _) => Err(vec![AuthoringDiagnostic::unsupported_capability(
            mutation.required_capability(),
            schema_id,
        )]),
        _ => Err(unknown_schema(schema_id)),
    }
}

fn list_records(source: &Source<'_>, schema_id: &str) -> WorkspaceResult<Vec<EntitySummary>> {
    match schema_id {
        "maps" => maps::list(source),
        _ => Err(unknown_schema(schema_id)),
    }
}

fn read_record(
    source: &Source<'_>,
    schema_id: &str,
    id: &EntityId,
) -> WorkspaceResult<EntityRecord> {
    match schema_id {
        "maps" => maps::read(source, id),
        _ => Err(unknown_schema(schema_id)),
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
