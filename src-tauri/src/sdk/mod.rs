pub mod game;
pub mod platform;
pub mod schema;
pub mod view;

pub use game::{
    AdapterError, AuthoringDiagnostic, AuthoringMutation, BaseProvenance, BytePatch,
    DiagnosticSeverity, EntityId, EntityRecord, EntitySummary, FieldLocation, GameAdapter,
    ProfileMatch, StagedEdit, UNKNOWN_GAME,
};
pub use platform::{BoundedDiff, ByteDiffHunk, PlatformAdapter, PlatformError, RomHeader};
pub use schema::{
    CapabilityDescriptor, CapabilityKind, EntitySchema, FieldConstraints, FieldDescriptor,
    FieldDisplay, FieldType, FieldValue, SchemaOperation,
};
pub use view::{
    FieldLimit, FieldOffer, NameEntry, Outcome, OutcomeNote, OutcomePart, OutcomePicture,
    OutcomePiece, Picture, RecordView,
};

#[cfg(test)]
mod tests;
