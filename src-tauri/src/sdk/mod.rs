pub mod game;
pub mod platform;
pub mod schema;

pub use game::{
    AdapterError, AuthoringDiagnostic, AuthoringMutation, BaseProvenance, BytePatch,
    DiagnosticSeverity, EntityId, EntityRecord, EntitySummary, FieldLocation, GameAdapter,
    ProfileMatch, StagedEdit,
};
pub use platform::{BoundedDiff, ByteDiffHunk, PlatformAdapter, PlatformError, RomHeader};
pub use schema::{
    CapabilityDescriptor, CapabilityKind, EntitySchema, FieldConstraints, FieldDescriptor,
    FieldType, FieldValue, SchemaOperation,
};

#[cfg(test)]
mod tests;
