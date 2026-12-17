pub mod game;
pub mod platform;
pub mod schema;

pub use game::{
    AdapterError, BaseProvenance, BytePatch, EntityId, EntityRecord, EntitySummary, GameAdapter,
    ProfileMatch, StagedEdit,
};
pub use platform::{BoundedDiff, ByteDiffHunk, PlatformAdapter, PlatformError, RomHeader};
pub use schema::{
    CapabilityDescriptor, CapabilityKind, EntitySchema, FieldConstraints, FieldDescriptor,
    FieldType, FieldValue,
};

#[cfg(test)]
mod tests;
