pub mod authoring;
mod authoring_merge;
mod authoring_steps;
pub mod bridge;
mod byte_suggestions;
mod edit_reasons;
pub mod emulator;
pub mod entities;
pub mod events;
pub mod field_diff;
mod file_diff;
pub mod map_look;
mod names;
pub mod patch;
pub mod pictures;
pub mod preview;
pub mod project;
pub mod registry;
pub mod source_workspace;
mod staged_edits;
pub mod version_names;
pub mod workspace;
mod workspace_files;
pub mod writer;

use std::path::PathBuf;
use std::sync::Arc;

use crate::emulator::service::EmulatorService;
use crate::sdk::PlatformAdapter;
use entities::AdapterCatalog;
use registry::{CommandRegistry, RuntimeError};

/// Registers every command the app offers, so other hosts give agents the same tools.
pub fn register_all_commands(
    reg: &mut CommandRegistry,
    platform: Arc<dyn PlatformAdapter>,
    catalog: AdapterCatalog,
    patch_root: PathBuf,
    emulator: Arc<EmulatorService>,
) -> Result<(), RuntimeError> {
    register_all_commands_with_workspaces(
        reg,
        platform,
        catalog,
        patch_root,
        emulator,
        Arc::new(source_workspace::SourceWorkspaceRegistry::new()),
    )
}

/// Registers every command while sharing a retained `SourceWorkspaceRegistry` handle with the host.
pub fn register_all_commands_with_workspaces(
    reg: &mut CommandRegistry,
    platform: Arc<dyn PlatformAdapter>,
    catalog: AdapterCatalog,
    patch_root: PathBuf,
    emulator: Arc<EmulatorService>,
    workspaces: Arc<source_workspace::SourceWorkspaceRegistry>,
) -> Result<(), RuntimeError> {
    registry::register_core_commands_with_adapters(reg, Arc::clone(&platform), catalog.clone())?;
    project::register_project_commands_with_adapters(reg, Arc::clone(&platform), catalog.clone())?;
    entities::register_entity_commands(reg, Arc::clone(&platform), catalog.clone())?;
    authoring::register_authoring_commands_with_workspaces(
        reg,
        Arc::clone(&platform),
        catalog.clone(),
        Arc::clone(&workspaces),
    )?;
    patch::register_patch_commands(reg, Arc::clone(&platform), catalog, patch_root)?;
    emulator::register_emulator_commands(reg, Arc::clone(&emulator))?;
    source_workspace::register_source_workspace_commands(reg, platform, emulator, workspaces)?;
    crate::scenarios::register_scenario_commands(reg)
}

#[cfg(test)]
mod replace_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod undo_tests;
