pub mod asset;
pub mod game;
pub mod map_look;
pub mod platform;
pub mod schema;
pub mod script;
pub mod view;
pub mod workspace;

pub use asset::{AssetInput, AssetSpec, EncodedGbaAsset, PaletteMode};
pub use game::{
    AdapterError, AuthoringDiagnostic, AuthoringMutation, BaseProvenance, BytePatch,
    DiagnosticSeverity, EntityId, EntityRecord, EntitySummary, FieldLocation, GameAdapter,
    ProfileMatch, StagedAuthoring, StagedEdit, UNKNOWN_GAME,
};
pub use map_look::{Direction, MapLook, MapMark, MarkKind, Reach, RecordRef};
pub use platform::{BoundedDiff, ByteDiffHunk, PlatformAdapter, PlatformError, RomHeader};
pub use schema::{
    BitFlagSpec, CapabilityDescriptor, CapabilityKind, EntitySchema, FieldConstraints,
    FieldDescriptor, FieldDisplay, FieldType, FieldValue, IntStorage, ListFieldSpec, MemberSchema,
    ScaledIntSpec, ScaledIntValue, SchemaOperation,
};
pub use script::{
    validate_script_program, BranchCondition, MovementStep, ScriptArgValue, ScriptBlock, ScriptOp,
    ScriptParamDescriptor, ScriptParamType, ScriptProgram, ScriptVerbDescriptor,
};
pub use view::{
    DerivedListItem, DerivedValue, EnableStorageAction, FieldAvailability, FieldLimit, FieldOffer,
    MemberCapabilities, NameEntry, Outcome, OutcomeNote, OutcomePart, OutcomePicture, OutcomePiece,
    OutcomePlace, Picture, RecordView, Shared, ValueOrigin,
};
pub use workspace::{
    BuildProfile, FilePatch, SourceWorkspaceAdapter, StagedFiles, StepRecord, WorkspaceBuildResult,
    WorkspaceFiles, WorkspaceResult, DEFAULT_BUILD_TIMEOUT_SECS,
};

#[cfg(test)]
mod tests;
