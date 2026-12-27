pub mod game;
pub mod map_look;
pub mod platform;
pub mod schema;
pub mod view;

pub use game::{
    AdapterError, AuthoringDiagnostic, AuthoringMutation, BaseProvenance, BytePatch,
    DiagnosticSeverity, EntityId, EntityRecord, EntitySummary, FieldLocation, GameAdapter,
    ProfileMatch, StagedEdit, UNKNOWN_GAME,
};
pub use map_look::{Direction, MapLook, MapMark, MarkKind, Reach, RecordRef};
pub use platform::{BoundedDiff, ByteDiffHunk, PlatformAdapter, PlatformError, RomHeader};
pub use schema::{
    BitFlagSpec, CapabilityDescriptor, CapabilityKind, EntitySchema, FieldConstraints,
    FieldDescriptor, FieldDisplay, FieldType, FieldValue, IntStorage, ListFieldSpec, MemberSchema,
    ScaledIntSpec, ScaledIntValue, SchemaOperation,
};
pub use view::{
    DerivedListItem, DerivedValue, EnableStorageAction, FieldAvailability, FieldLimit, FieldOffer,
    MemberCapabilities, NameEntry, Outcome, OutcomeNote, OutcomePart, OutcomePicture, OutcomePiece,
    OutcomePlace, Picture, RecordView, Shared, ValueOrigin,
};

#[cfg(test)]
mod tests;
