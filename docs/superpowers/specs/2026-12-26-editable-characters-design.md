# Editable Characters: Declared Members, Derived Values, Three Honest States, and Safe Repointing

Date: 2026-12-26. Status: Approved for implementation across PR 4, PR 5, and PR 6. Governed by [ADR-0021](../../adrs/ADR-0021-declared-members-derived-values-and-safe-repointing.md).

## Intent
Make every record with repeating members (such as a character's team, a vessel's crew, or a driver's installed parts) fully editable by both people and agents without putting a single game-specific word in the SDK, runtime, MCP server, or WebView.

Today `Gen3Adapter` hardcodes two member fields (`party_0_species` and `party_0_lvl`) in `PartyLayout`, hides everything else on a member (such as scaled strength values, ordered skill lists, held gear, and worked-out traits), and refuses any change that upgrades a member layout or grows a team. This design replaces that hardcoded path with generic SDK primitives, declarative profile layouts, worked-out values, three honest availability states, and safe free-space repointing.

## Core Model: Three Honest States
The SDK, runtime, agent tools, and screens know only generic concepts: **a record has members, members have values, some values form an ordered list or bitset or scaled number, some values are worked out (derived), and every value has one of three honest states**:

| State | Meaning | Person sees | Agent sees |
| --- | --- | --- | --- |
| **Stored here** (`stored`) | Stored on this record and editable now. | Normal row on matte stone; fills with lead colour when edited or clear glass when suggested. | Value in `record.fields`; absent from `availability` (or `state: "stored"`). |
| **Can be stored** (`can_be_stored`) | Supported by the game, but this record's current layout has no room yet. | Muted row on matte stone with plain `reason`; in PR 5, offers an action button and previews what else changes before saving. Never clear glass. | `availability[field] = { state: "can_be_stored", reason, enable_action? }`. |
| **Not stored** (`not_stored`) | Read-only or worked out; cannot be stored directly in this record's binary format. | Quiet recessed matte-stone block showing the worked-out value, plain `reason`, and links to what decides it (or a plain statement if nothing in the ROM can change it). Never resin sentences, never clear glass. | `availability[field] = { state: "not_stored", reason }` and/or entry in `derived`. |

**Hard boundary:** Game-specific words, binary layouts, and formulas appear **only** in `src-tauri/profiles/*.toml` and `src-tauri/src/adapters/`. Never in `src-tauri/src/sdk/`, `src-tauri/src/runtime/`, `src-tauri/src/mcp/`, or `src/`.

**Backward compatibility:** Existing field names (`party_0_lvl`, `party_0_species`, etc.) stay identical and remain directly editable and committable on post-layout-change revisions. Proposals already saved in SQLite remain readable and previewable against their `expected_revision`; under optimistic concurrency (`writer.rs`), a pending proposal created at rev-0 becomes `stale` once a layout change commits as rev-1 (and stays committable if rewound to rev-0).

---

## Exact Rust SDK & Runtime Contract

All additions use `#[serde(default)]` / `skip_serializing_if` to preserve **JSON wire and persisted-SQLite compatibility** for older payloads and adapters. Because Rust struct literals (`EntitySchema`, `FieldDisplay`, `NameEntry`, `OutcomePiece`, `RecordView`) are exhaustive, E1–E3 update existing test adapters in `src-tauri/tests/made_up/*.rs` (or add concise default/builder helpers) alongside the struct extensions.

### `src-tauri/src/sdk/schema.rs`

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntitySchema {
    pub id: String,
    pub label: String,
    pub fields: Vec<FieldDescriptor>,
    #[serde(default)]
    pub operations: Vec<SchemaOperation>,
    #[serde(default)]
    pub creation_template: Option<BTreeMap<String, FieldValue>>,
    /// Repeating member list metadata when this record owns structured members.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub members: Option<MemberSchema>,
}

/// Declares a repeating list of members owned by a record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberSchema {
    /// Section heading (e.g., "Squad", "Crew").
    pub label: String,
    /// Singular label for one member (e.g., "Member", "Crew member").
    pub item_label: String,
    pub min_count: u8,
    pub max_count: u8,
    /// Field name holding the member count, when stored explicitly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_field: Option<String>,
    /// Field name (`List<U8>` of 0-based source slot indices) for atomic add/remove/reorder (PR 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_field: Option<String>,
    /// Sentinel value inside `order_field` meaning "insert a default-initialized new member" (default 255).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_slot_sentinel: Option<u8>,
    /// Ordered sub-group headings shown inside an expanded member.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
    /// Static profile capabilities for member mutation (PR 5; false in PR 4).
    /// Dynamic ROM/record capacity is reported via `RecordView.limits` and `availability`.
    #[serde(default)]
    pub can_add: bool,
    #[serde(default)]
    pub can_remove: bool,
    #[serde(default)]
    pub can_reorder: bool,
    /// Plain reason shown when add/remove/reorder is unavailable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resize_reason: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FieldDisplay {
    pub short_label: Option<String>,
    pub group: Option<String>,
    pub member: Option<u8>,
    /// Sub-group heading inside an expanded member (from `MemberSchema.groups`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_group: Option<String>,
    pub names: Option<String>,
    pub picture: Option<String>,
    /// Target schema id for cross-record jump when this field holds an ID into another table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_schema: Option<String>,
    pub technical: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntStorage {
    U8,
    U16,
    U32,
}

/// Integer stored on `0..=raw_max` and displayed on `0..=display_max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScaledIntSpec {
    pub storage: IntStorage,
    pub raw_max: u32,
    pub display_max: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BitFlagSpec {
    pub bit: u8,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListFieldSpec {
    pub item_type: Box<FieldType>,
    pub item_constraints: FieldConstraints,
    pub min_len: usize,
    pub max_len: usize,
    /// Trailing fill value in fixed-size storage (e.g., `FieldValue::U16(0)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_value: Option<Box<FieldValue>>,
    /// Refuse empty slots before non-empty entries when true.
    #[serde(default)]
    pub gapless: bool,
    /// Refuse duplicate entries when true.
    #[serde(default)]
    pub unique: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FieldType {
    U8,
    U16,
    U32,
    I8,
    I16,
    I32,
    Bool,
    Text { max_len: usize },
    Pointer,
    Enum { variants: Vec<String> },
    Bytes { len: usize },
    EntityRef { target_schema: String },
    ScaledInt(ScaledIntSpec),
    Bitset {
        bits: Vec<BitFlagSpec>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_selected: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_selected: Option<u8>,
    },
    List(ListFieldSpec),
}

/// Wire value for `FieldType::ScaledInt`. On read, `raw` is always present and `display` is `None`
/// if `raw > raw_max`. On write, callers send `display` (or explicit `raw`); `{}` is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScaledIntValue {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum FieldValue {
    U8(u8),
    U16(u16),
    U32(u32),
    I8(i8),
    I16(i16),
    I32(i32),
    Bool(bool),
    Text(String),
    Pointer(u32),
    Enum(String),
    Bytes(Vec<u8>),
    EntityRef(String),
    ScaledInt(ScaledIntValue),
    Bitset(u32),
    List(Vec<FieldValue>),
}
```

### `src-tauri/src/sdk/view.rs`

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameEntry {
    pub value: u32,
    pub name: String,
    /// Concise secondary metadata for pickers and agents (e.g., "Heavy · 90").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutcomePiece {
    pub picture: Option<OutcomePicture>,
    pub title: OutcomePart,
    pub details: Vec<OutcomePart>,
    /// Short one-line summary of what is special on a collapsed member row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

/// Honest availability state for a field on one record.
/// Fields absent from `RecordView.availability` default to `Stored`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum FieldAvailability {
    Stored,
    CanBeStored {
        reason: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        enable_action: Option<EnableStorageAction>,
    },
    NotStored {
        reason: String,
    },
}

/// Triggers a layout upgrade through the normal `change_preview` / `entity_propose` pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnableStorageAction {
    pub label: String,
    pub impact: String,
    pub field: String,
    pub value: FieldValue,
}

/// A worked-out value computed from other fields or records, updated in Now and After.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DerivedValue {
    pub id: String,
    pub label: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<DerivedListItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decided_by: Vec<ValueOrigin>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DerivedListItem {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<RecordRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ValueOrigin {
    Field { field: String, label: String },
    Record { record: RecordRef, label: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordView {
    pub record: EntityRecord,
    pub names: BTreeMap<String, String>,
    pub limits: BTreeMap<String, FieldLimit>,
    pub outcome: Option<Outcome>,
    #[serde(default)]
    pub shared: Option<Shared>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub availability: BTreeMap<String, FieldAvailability>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub derived: Vec<DerivedValue>,
}
```

### `src-tauri/src/sdk/game.rs` & Runtime Command Additions (`src-tauri/src/runtime/entities.rs`)

- **`GameAdapter` base-aware views (PR 5):** Add default-delegating `view_entity_with_base(&self, rom, schema_id, id, base: Option<BaseProvenance<'_>>)` and `view_entities_with_base(...)` (defaulting to `self.view_entity` / `self.view_entities`, matching `match_rom_with_base` and `stage_edit_with_base`). `runtime/preview.rs` and `runtime/entities.rs` pass `Some(game.base())` so `Gen3Adapter` can verify rev-0 free-space emptiness when computing dynamic `limits` and `EnableStorageAction` (and `stage_edit_with_base` still re-verifies authoritatively).
- **`EntityGetResponse`** gains `#[serde(default, skip_serializing_if = "BTreeMap::is_empty")] pub availability: BTreeMap<String, FieldAvailability>` and `#[serde(default, skip_serializing_if = "Vec::is_empty")] pub derived: Vec<DerivedValue>` directly from `view_entity_with_base`.
- **`entity_names`** (`EntityNamesParams`) gains optional `query: Option<String>` (case-insensitive substring match against `name` and `detail`), `offset: Option<usize>`, and `limit: Option<usize>`:
  - `DEFAULT_ENTITY_NAMES_LIMIT = 50`, `MAX_ENTITY_NAMES_LIMIT = 200` (applied whenever `query` or `offset` is sent without `limit`, or when `limit` is provided; `limit == 0` or `limit > 200` returns `INVALID_PARAMS`).
  - When all three (`query`, `offset`, `limit`) are omitted, returns the full list (within `MAX_ENTITY_BATCH_RESPONSE_BYTES`) with `offset = 0`, `limit = names.len()`, `total = names.len()`, `truncated = false`, `next_offset = None` (preserving existing UI `useNames.ts`).
  - Command description must obey `src-tauri/tests/runtime_contracts.rs` plain-language rules (no `"metadata"`, `"offset"`, `"paginated"`, `"pagination"`, `"field"`, `"fields"`, `"schema"`, `"entity"`, `"entities"`; end with `.`), e.g.: `"List or search the names behind a value's numbers."`
- **`change_preview`** already returns `before: RecordView` and `after: Option<RecordView>`, so both `availability` and `derived` flow automatically for Now and After.

---

## Exact TypeScript Wire Types (Ready for Parallel S1 & S2 Work)

Frontend builders (S1 `CRT-125`, S2 `CRT-126`) can implement against these exact wire contracts immediately using clean-room mock data in `src/ipc/madeUpGames.ts`, in parallel with Rust tasks E1–E3.

### `src/ipc/types.ts`

```ts
export type NumberKind = "u8" | "u16" | "u32" | "i8" | "i16" | "i32";
export type IntStorage = "u8" | "u16" | "u32";

export interface ScaledIntSpec {
  readonly storage: IntStorage;
  readonly raw_max: number;
  readonly display_max: number;
}

export interface BitFlagSpec {
  readonly bit: number;
  readonly label: string;
  readonly description?: string | null;
}

export interface ListFieldSpec {
  readonly item_type: FieldType;
  readonly item_constraints: FieldConstraints;
  readonly min_len: number;
  readonly max_len: number;
  readonly empty_value?: FieldValue | null;
  readonly gapless?: boolean;
  readonly unique?: boolean;
}

export type FieldType =
  | { readonly kind: NumberKind }
  | { readonly kind: "bool" }
  | { readonly kind: "text"; readonly max_len: number }
  | { readonly kind: "pointer" }
  | { readonly kind: "enum"; readonly variants: readonly string[] }
  | { readonly kind: "bytes"; readonly len: number }
  | { readonly kind: "entity_ref"; readonly target_schema: string }
  | ({ readonly kind: "scaled_int" } & ScaledIntSpec)
  | {
      readonly kind: "bitset";
      readonly bits: readonly BitFlagSpec[];
      readonly min_selected?: number | null;
      readonly max_selected?: number | null;
    }
  | ({ readonly kind: "list" } & ListFieldSpec);

export interface FieldDisplay {
  readonly short_label: string | null;
  readonly group: string | null;
  readonly member: number | null;
  readonly member_group?: string | null;
  readonly names: string | null;
  readonly picture: string | null;
  readonly link_schema?: string | null;
  readonly technical: boolean;
}

export interface MemberSchema {
  readonly label: string;
  readonly item_label: string;
  readonly min_count: number;
  readonly max_count: number;
  readonly count_field?: string | null;
  readonly order_field?: string | null;
  readonly new_slot_sentinel?: number | null;
  readonly groups?: readonly string[];
  readonly can_add?: boolean;
  readonly can_remove?: boolean;
  readonly can_reorder?: boolean;
  readonly resize_reason?: string | null;
}

export interface EntitySchema {
  readonly id: string;
  readonly label: string;
  readonly fields: readonly FieldDescriptor[];
  readonly members?: MemberSchema | null;
}
```

### `src/inspector/model.ts` & `src/outcome/model.ts` (Zero Circular Imports)

Define `ScaledIntValue`, `FieldValue`, `EnableStorageAction`, `FieldAvailability`, `DerivedListItem`, `ValueOrigin`, `DerivedValue`, and `RecordDetail` cleanly so `src/inspector/model.ts` owns `RecordDetail` (as it does today) and `src/outcome/model.ts` imports/re-exports from it without cycles (moving `RecordRef` into `src/ipc/types.ts` or `src/inspector/model.ts`).

```ts
// src/ipc/types.ts (shared primitive ref — avoids inspector <-> outcome cycle)
export interface RecordRef {
  readonly schema_id: string;
  readonly id: string;
}

// src/inspector/model.ts
export interface ScaledIntValue {
  readonly display?: number | null;
  readonly raw?: number | null;
}

export type FieldValue =
  | { readonly kind: NumberKind | "pointer"; readonly value: number }
  | { readonly kind: "bool"; readonly value: boolean }
  | { readonly kind: "text" | "enum" | "entity_ref"; readonly value: string }
  | { readonly kind: "bytes"; readonly value: readonly number[] }
  | { readonly kind: "scaled_int"; readonly value: ScaledIntValue }
  | { readonly kind: "bitset"; readonly value: number }
  | { readonly kind: "list"; readonly value: readonly FieldValue[] };

export interface EnableStorageAction {
  readonly label: string;
  readonly impact: string;
  readonly field: string;
  readonly value: FieldValue;
}

export type FieldAvailability =
  | { readonly state: "stored" }
  | {
      readonly state: "can_be_stored";
      readonly reason: string;
      readonly enable_action?: EnableStorageAction | null;
    }
  | {
      readonly state: "not_stored";
      readonly reason: string;
    };

export interface DerivedListItem {
  readonly text: string;
  readonly detail?: string | null;
  readonly target?: RecordRef | null;
}

export type ValueOrigin =
  | { readonly kind: "field"; readonly field: string; readonly label: string }
  | { readonly kind: "record"; readonly record: RecordRef; readonly label: string };

export interface DerivedValue {
  readonly id: string;
  readonly label: string;
  readonly value: string;
  readonly items?: readonly DerivedListItem[];
  readonly member?: number | null;
  readonly group?: string | null;
  readonly reason: string;
  readonly decided_by?: readonly ValueOrigin[];
}

export interface RecordDetail {
  readonly record: EntityRecord;
  readonly names: Readonly<Record<string, string>>;
  readonly limits: Readonly<Record<string, FieldLimit>>;
  readonly availability?: Readonly<Record<string, FieldAvailability>>;
  readonly derived?: readonly DerivedValue[];
}

// src/outcome/model.ts (re-exports the above + extends NameEntry & OutcomePiece)
export interface NameEntry {
  readonly value: number;
  readonly name: string;
  readonly detail?: string | null;
}

export interface OutcomePiece {
  readonly picture: OutcomePicture | null;
  readonly title: OutcomePart;
  readonly details: readonly OutcomePart[];
  readonly summary?: string | null;
}
```

### Required Frontend & Runtime Wire Touchpoints (S1 & E2)
Every file below must be updated alongside the types above so new kinds and unavailable fields are never rejected or filtered out:
- **`src/ipc/contracts.ts`:** Extend `parseFieldType` (`i32`, `scaled_int`, `bitset`, `list` — rejecting nested `list` inside `list`, max depth 1), `parseDisplay` (`member_group`, `link_schema`), and `parseSchema` (`members`).
- **`src/inspector/model.ts`:** Add `i32` to `NUMBER_RANGE`; extend `parseWireField` (reject nested `list` and empty `scaled_int` `{}`), `fieldValuesEqual` (`scaled_int` display-only no-op equivalence, `bitset`, `list`), `validateFieldValue`/`validateDraft`, and `parseRecordDetail` (`availability`, `derived`).
- **`src/approvals/model.ts`:** Extend `formatFieldValue` for `scaled_int`, `bitset`, and `list`.
- **`src/inspector/readRecords.ts`, `SelectedRecord.tsx`, `SchemaInspector.tsx`, `src/outcome/ValueRows.tsx`:** Forward `availability` and `derived` through `SelectedRecord` -> `SchemaInspector` -> `RecordChange` -> `ValueRows`; include fields present in `availability` (not only `draft.baseline` / `p.values`) in `activeFields` and `present` so `CanBeStored` and `NotStored` fields render instead of being dropped.
- **`src/outcome/model.ts`, `src-tauri/src/adapters/gen3/outcome.rs`, `src-tauri/src/runtime/names.rs`:** Parse `OutcomePiece.summary` and `NameEntry.detail`; handle `I32` and named `List` fields in `FieldNames::of`, `RecordNames::tell_apart`, and `namesFor` (in `RecordView.names`, a named `List` field joins resolved/disambiguated item names with `", "`, while UI pickers and agents look up individual choice IDs via `useNames` / `entity_names`).

---

## Key Invariants & Math

### 1. Scaled Integer Math & Wire Validation (`ScaledInt`)
Given `raw_max` and `display_max` (`0 < display_max <= raw_max`, e.g., `raw_max = 255`, `display_max = 31`):
- **Read (`raw_to_display`):** If `raw <= raw_max`, `display = Some(((u64::from(raw) * u64::from(display_max)) / u64::from(raw_max)) as u32)`. If `raw > raw_max`, `display = None` — show the raw integer as-is and never guess or clamp!
- **Write (`display_to_raw`):** Smallest `raw` whose floor-scaled display equals `d`:
  `raw = ((u64::from(d) * u64::from(raw_max)) + u64::from(display_max) - 1) / u64::from(display_max)` (i.e., `ceil(d * raw_max / display_max)`).
  Check for `255 / 31`: `0 -> 0`, `1 -> 9`, `15 -> 124`, `31 -> 255`, and `(raw * 31) / 255 == d` for all `d` in `0..=31`.
- **Strict wire rules (enforced in UI, `edit_reasons`, and `stage_edit`):**
  - `ScaledIntValue` uses `#[serde(deny_unknown_fields)]`; `{ display: None, raw: None }` (`{}`) is strictly refused.
  - `display: Some(d)` must satisfy `d <= display_max`.
  - `raw: Some(r)` must satisfy `r <= raw_max` for any **new** write (an existing untouched ROM value with `raw > raw_max` is never an error, and member reorder copies its raw bytes verbatim via `order_field`, but callers cannot write a brand-new `raw > raw_max`).
  - When **both** `display: Some(d)` and `raw: Some(r)` are provided: they agree iff `r <= raw_max && raw_to_display(r) == Some(d)` (allowing any `raw` in that display bucket, such as `{ display: 12, raw: 100 }` echoed back from `entity_get`). If they disagree, refuse with an instructive hint telling the caller to omit `raw`, e.g. `{"kind":"scaled_int","value":{"display":31}}`.
  - **No-churn & `edit_reasons` equivalence:** `scaled_values_equivalent` treats `{ display: Some(d), raw: None }` as equal to a held `{ display: Some(d), raw: Some(current_raw) }` in `read_values`, `check_limits_after`, `stage_edit`, and `fieldValuesEqual` — so `100` is never rewritten to `99` and `edit_reasons` treats it as a clean no-op. `what_to_send` always emits `{"kind":"scaled_int","value":{"display":15}}`.

### 2. Shared-Byte & Shared-Word Patch Merging
- `bits = [first_bit, width]` supports `length` 1 (`u8`), 2 (`u16`), or 4 (`u32`), and `kind = "bool"` when `width == 1`.
- `stage_edit` accumulates bitfield and `Bitset` edits keyed by byte offset (splitting multi-byte words into a byte map seeded from `rom[offset]`) and emits **at most one `BytePatch` per touched byte/contiguous word**. Two fields sharing a byte or 32-bit word never emit overlapping patches and never clobber untouched bits.
- `Bitset` preserves undeclared/reserved bits unless explicitly masked in profile validation; `min_selected` / `max_selected` counts only declared bits.

### 3. Ordered Lists (`List`)
- **Nesting depth cap = 1:** `FieldType::List` forbids `FieldType::List` as `item_type` (rejected at profile load, `contracts.ts`, and `edit_reasons.rs`), and `FieldValue::List` rejects nested `FieldValue::List` elements in `parseWireField` and `edit_reasons.rs` (prevents recursive JSON DoS).
- Fixed-size storage writes `items` sequentially and fills unused trailing slots with `empty_value` (e.g., `0u16`), emitting one contiguous `BytePatch`.
- On read, trailing `empty_value` entries are stripped, **but interior empty entries are preserved** so a pre-existing gap in a ROM is never silently hidden.
- On write, `gapless = true` refuses any `empty_value` before a non-empty entry; `min_len` refuses fewer than `min_len` entries (e.g., 0 entries on a 1..=4 list); `item_constraints` refuses out-of-range/unknown IDs.
- `locate_fields` maps the full fixed list span (`max_len * item_len` bytes) to the list field name so `rom_diff` reports zero unnamed bytes.

### 4. Three-Layer Limit Checking
Every constraint (`min`/`max`, `I32`, `ScaledInt` display range, `Bitset` `min_selected`/`max_selected`/declared mask, `List` `min_len`/`max_len`/`gapless`/`unique`/item bounds, and `FieldAvailability::Stored`) is enforced identically in:
1. **Screen:** `src/inspector/model.ts` (`validateFieldValue`, `validateDraft`)
2. **Runtime preview & proposal:** `src-tauri/src/runtime/edit_reasons.rs` (`read_values`, `check_limits_after`)
3. **Adapter save path:** `stage_edit` / `stage_edit_with_base`

Unusual-but-legal values (such as a skill a species does not learn by level-up) emit a non-blocking `OutcomeNote`, never an error.

### 5. Derived Values in `Gen3Adapter` (E3)
For Gen 3 trainer members, `view_entity` computes deterministic derived values on both `before` and `after` ROM copies:
- **Personality-driven traits (nature, ability, gender):** Computed deterministically from trainer name bytes, member species name bytes, trainer gender bit, and double-battle flag, combined with the species table's ability slots and gender-threshold byte. *(Exact byte-sum and gender-salt constants are marked to be verified against the engine reference and confirmed by an `#[ignore]`d `CARTRIDGE_EMERALD_ROM` test during E3 before shipping.)*
- **Default moves:** When a team's layout does not store custom moves (`bit 0 == 0`), scans the species's level-up learnset table up to the member's level and returns the last 4 entries as a `DerivedValue` with `items` (and `decided_by` pointing to `party_{i}_species` and `party_{i}_lvl`).
- **Unstored EVs:** Reported explicitly on normal trainer members via `FieldAvailability::NotStored { reason: "Always 0 for normal trainers; storing them needs new game code." }`.
- Renaming the trainer or toggling `double_battle` updates `after.derived` immediately in `change_preview`.

---

## Declarative TOML Profile Syntax

Profiles replace the hardcoded `[tables.<id>.party]` block with declarative `[tables.<id>.members]` while keeping exact field names (`{prefix}_{slot}_{field}`, e.g. `party_0_species`, `party_0_lvl`).

```toml
# Example using a clean-room crew-game layout (same syntax applies to Gen 3 profiles).
[tables.squads.members]
prefix = "party"              # produces party_0_role, party_0_lvl, ...
label = "Crew"
item_label = "Member"
ptr_field = "crew_ptr"
size_field = "crew_size"
flags_field = "crew_flags"
max_count = 6
valid_flags_mask = 3
groups = ["Basics", "Skills", "Gear", "Strength"]
outcome_title = "role"
outcome_picture = "role"
outcome_primary = { field = "lvl", format = "Lv {value}" }

# Each layout variant selected by (flags & flags_mask) == flags_value:
[[tables.squads.members.layouts]]
flags_value = 0
stride = 8
fields = { strength = 0, lvl = 2, role = 4 }

[[tables.squads.members.layouts]]
flags_value = 1
stride = 16
fields = { strength = 0, lvl = 2, role = 4, skills = 6 }

[[tables.squads.members.layouts]]
flags_value = 2
stride = 8
fields = { strength = 0, lvl = 2, role = 4, gear = 6 }

[[tables.squads.members.layouts]]
flags_value = 3
stride = 16
fields = { strength = 0, lvl = 2, role = 4, gear = 6, skills = 8 }

[[tables.squads.members.fields]]
name = "role"
label = "Member {slot} role"
short_label = "Role"
member_group = "Basics"
kind = "u16"
length = 2
min = 1
max = 200
names = "roles"
picture = "roles"
link_schema = "roles"

[[tables.squads.members.fields]]
name = "lvl"
label = "Member {slot} level"
short_label = "Level"
member_group = "Basics"
kind = "u8"
length = 1
min = 1
max = 100

[[tables.squads.members.fields]]
name = "strength"
label = "Member {slot} strength"
short_label = "Strength"
member_group = "Strength"
kind = "scaled_int"
length = 2
raw_max = 255
display_max = 31

[[tables.squads.members.fields]]
name = "gear"
label = "Member {slot} gear"
short_label = "Gear"
member_group = "Gear"
kind = "u16"
length = 2
min = 0
max = 300
names = "gear"
link_schema = "gear"
missing_state = "can_be_stored"
missing_reason = "This layout does not store gear yet."

[[tables.squads.members.fields]]
name = "skills"
label = "Member {slot} skills"
short_label = "Skills"
member_group = "Skills"
kind = "list"
item_kind = "u16"
item_length = 2
min_len = 1
max_len = 4
item_min = 1
item_max = 350
empty_value = 0
gapless = true
names = "skills"
link_schema = "skills"
missing_state = "can_be_stored"
missing_reason = "Uses default skills until custom skills are enabled."

# PR 5: declared free-space ranges for repointing (shared with CRT-052).
[[free_space]]
start = 0x00E00000            # illustrative clean-room offset
end = 0x00F00000
fill_byte = 0xFF
guard_bytes = 16
```

Top-level record fields also gain:
- `kind`: `"u8" | "u16" | "u32" | "i8" | "i16" | "i32" | "bool" | "gen3_text" | "gba_ptr" | "scaled_int" | "bitset" | "list"`
- `bits = [first_bit, width]` valid on `length` 1, 2, or 4 (`width == 1` allowed with `kind = "bool"`).
- `flags = [{ bit = 0, label = "..." }, ...]` + optional `min_selected` / `max_selected` for `kind = "bitset"`.
- Per-table shape checks on supporting tables (`[tables.<id>.shape_check]`, PR 6) so a failed check disables only that table, never the whole game.

---

## PR 5: Making Room, Safe Repointing & Evolved Guard Rule

### 1. Wire Contract for Layout Upgrades & Atomic Member Add/Remove/Reorder
- **Layout upgrades (`EnableStorageAction`):** Raw `party_flags` stays `readonly = true, technical = true`. In PR 5, the profile declares explicit monotonic `Bool` upgrade fields (e.g., `party_has_moves`, `party_has_items`, with `readonly = false, technical = true`). Setting `false -> true` is accepted by `read_values`, `buildChangedFields`, and `stage_edit_with_base` (and triggers in-place upgrade or free-space repoint + default fills); downgrading `true -> false` is refused (`"Can't turn off a stored layout; use Undo instead"`). `EnableStorageAction` sets `{ field: "party_has_moves", value: FieldValue::Bool(true) }` (or `"party_has_items"`), flowing through normal `change_preview` -> `entity_propose` -> `proposal_commit`.
- **Atomic member add, remove-middle, and reorder (`order_field`):** When `[tables.<id>.members]` enables member mutation, it declares `order_field` (e.g., `party_order: FieldType::List<U8>`) with `new_slot_sentinel = 255`:
  - Reads as `[0, 1, ..., size - 1]` (current 0-based source slot indices).
  - **Reorder:** sending `[2, 1, 0]` copies the **raw entry bytes** of original slot 2 -> 0, 1 -> 1, 0 -> 2, preserving out-of-scale raw IVs (`raw > 255`) and untouched padding bytes verbatim.
  - **Remove middle:** sending `[0, 2]` copies raw bytes of slots 0 and 2 and decrements `size_field` to `2` atomically.
  - **Add:** sending `[0, 1, 2, 255]` appends a default-initialized new member (and any `party_3_*` edits in the same `StagedEdit` apply on top of the initialized slot).
  - `stage_edit_with_base` validates `min_count <= len <= max_count`, unique existing indices `< orig_size` (with `255` allowed for new slots), refuses conflicting `order_field` + `size_field` in the same edit, and keeps direct `size_field` shrinking backward-compatible.
- **Batch allocation & base provenance:** `Gen3Adapter::stage_each_with_base` creates **one** `AllocationSession` seeded with `(base.rom, rom, &self.profile.free_space)` and threads it across all edits in the batch (failing closed when `base` is `None` and repointing is needed), so two records repointing in one `entity_batch_propose` / `change_preview` never allocate overlapping spans.
- **Static vs. dynamic capacity:** `MemberSchema::{can_add, can_remove, can_reorder}` reflects static profile support (`[[free_space]]` declared). Dynamic per-record/per-ROM room (e.g. when `[[free_space]]` fills up) is reported via `RecordView.limits[count_field]` and `availability[field].enable_action` computed by `view_entity_with_base`.

### 2. In-Place Layout Upgrades vs. Free-Space Repointing
- **In-place upgrade (ONLY when `orig.ptr` is NOT shared with another record):**
  - Turning on held items on an 8-byte layout (`flags 0 -> 2`) writes `0u16` into offset `6` (previously unused padding) for every member and flips `flags` bit 1. Total size is unchanged (`8 * size`).
  - Turning on held items on a 16-byte custom-moves layout (`flags 1 -> 3`) shifts each member's 4 moves from offset `6..14` to `8..16`, writes `0u16` at offset `6..8`, and flips `flags` bit 1. Total size is unchanged (`16 * size`).
- **Repointing into `[[free_space]]` (needed when stride grows `8 -> 16`, count grows, OR the rev-0 pointer is shared with another record):**
  - Uses `FreeSpaceAllocator` / `AllocationSession` from `CRT-052` (`src-tauri/src/adapters/gba_platform.rs`).
  - Scans only profile-declared `[[free_space]]` ranges with 4-byte alignment and `guard_bytes` (default 16) margin.
  - Verifies every allocated byte (and guard margin) equals `fill_byte` in **both** rev-0 (`base.rom`) **and** the current `rom`.
  - Never overlaps any other allocated table or another allocation in the same batch proposal.
  - Turning on custom moves fills untouched members with their derived default level-up moves; turning on held items fills untouched members with `0` (none).
  - **Shared pointers:** If two records share `orig.ptr`, any layout upgrade or resize copies **only the edited record** into `[[free_space]]`. The peer keeps `orig.ptr` untouched, and `notes` warns the user before saving.
  - **Missing or full `[[free_space]]`:** Fields requiring free space remain in `FieldAvailability::CanBeStored { reason, enable_action: None }`; nothing else breaks or downgrades.

### 3. Provenance Guard Evolution (`verify_table_integrity` & `src-tauri/AGENTS.md`)
Today `verify_table_integrity` rejects any record whose `ptr != orig.ptr || flags != orig.flags || size > orig.size`. In PR 5, `verify_rom_bytes` passes **one shared cross-table free-space span ledger** across all repointable tables (member tables + PR 6 learnsets):
1. `current.flags` must match a declared layout variant (`flags & !valid_flags_mask == 0`).
2. **Count bounds:** If `orig.size == 0`, require `current.size == 0 && current.ptr == 0`; if `orig.size > 0`, require `min_count <= current.size <= max_count` (`size == 0` is strictly refused).
3. **If `current.ptr == orig.ptr` (in-place):**
   - Require `current.total_bytes <= orig.total_bytes` (including terminator bytes for sentinel-terminated tables); AND
   - If another record shares `orig.ptr` and still has `current.ptr == orig.ptr`, require `current.flags == orig.flags` (shared pointers can never diverge in layout in place).
4. **If `current.ptr != orig.ptr` (repointed):**
   - `current.offset` is 4-byte aligned (or layout alignment);
   - `[current.offset .. current.offset + current.total_bytes]` (including terminator bytes for sentinel-terminated tables) lies wholly inside one declared `[[free_space]]` range;
   - Every byte in that span equals `fill_byte` in `base.rom` (rev-0);
   - Span does not overlap any existing entry in the shared cross-table free-space ledger (and is inserted into the ledger).
5. **Load-time profile check:** `validate_profile` rejects any `[[free_space]]` range that is empty, out of bounds, overlaps another `[[free_space]]` range, overlaps `[signatures]`, or overlaps any fixed table span. Pointing outside `[[free_space]]` (including at another record's rev-0 table) remains **strictly refused** (`DowngradedToLayer1`).

Undo, checkpoints, BPS patch export, and opening older revisions all keep working because every revision is checked against the same immutable rev-0 `BaseProvenance`.

---

## PR 6: Supporting Tables & Bidirectional Links

All new tables use per-table shape checks: if a table's check fails on a modified ROM, only that table is disabled and all other tables keep working.
1. **Facility preset sets:** species, 4-entry move list (`gapless`, `min_len = 1`), held item, nature, and 6-bit EV spread `Bitset` (`min_selected = 1`). Derived EV breakdown uses the exact vanilla Gen 3 formula `(u8)(510 / popcount)` (low-byte truncation with no cap: `1 -> 254`, `2 -> 255`, `3 -> 170`, `4 -> 127`, `5 -> 102`, `6 -> 85`; 0 selected stats refused at all 3 layers; confirmed by the `#[ignore]`d `CARTRIDGE_EMERALD_ROM` test).
2. **Species:** base stats, types, abilities, wild held items, EV yield, catch rate, growth rate.
3. **Moves:** power, type, accuracy, PP, effect chance, target, priority, and effect (naming only verified effects; unknown IDs shown cleanly).
4. **Items:** price and hold effect; executable code pointers stay `readonly = true, technical = true`.
5. **Level-up learnsets (sentinel-terminated member schema):**
   - Each species `id` holds a 4-byte `learnset_ptr` (`gba_ptr`, `readonly = true, technical = true`).
   - `[tables.learnsets.members]` makes `size_field` and `flags_field` **optional** and adds `terminator_u16 = 0xFFFF` (2 bytes) with a fixed `stride = 2` layout whose fields are `entry_{slot}_move` (`u16`, `bits = [0, 9]`, `names = "moves"`, `link_schema = "moves"`) and `entry_{slot}_level` (`u8`, `bits = [9, 7]`, `1..=100`), plus `entry_order` (`List<U8>`) for atomic add/remove/reorder.
   - Reading scans 2-byte entries until `0xFFFF` (failing that table's shape check if `max_count` or ROM end is reached first).
   - Editing in place modifies existing entries when `new_count <= orig_count` and unshared; growing writes `new_count * 2` bytes **plus the 2-byte `0xFFFF` terminator** via `AllocationSession` into `[[free_space]]`, and `verify_table_integrity` registers the full `(count * 2) + 2` byte span (including the terminator) in the shared cross-table free-space ledger.
6. **Bidirectional links:**
   - Forward: member -> species, moves, held item via `FieldDisplay.link_schema`.
   - Reverse: species, moves, and items report who uses them via existing `RecordView.shared` (`Shared` reach count shown before saving).
7. **Opt-in real-ROM verification:** One `#[ignore]`d test reading `CARTRIDGE_EMERALD_ROM` verifies every table's shape, round-trip read/stage invariants, and derived math while printing **zero** retail names or values.

---

## UI Component Plan (`src/outcome/` & `src/inspector/`)

Build **once** inside `src/outcome/` (`RecordChange` -> `ValueRows` -> `ValueRow`) and `src/inspector/fieldRenderers.tsx`. Because `SchemaInspector.tsx` (Records), `MapEditor.tsx` (beside the map + map review), and `SuggestedRecordList.tsx` (`ProposalCard` + `ProposalReviewBar`) all render `<RecordChange />`, every surface inherits the new editors automatically.

| New / Updated Part | Location | Behavior & Design-Language Compliance (`docs/design-language.md` + `@kb.ui/react` 0.15) |
| --- | --- | --- |
| `MemberAccordion` | `src/outcome/MemberAccordion.tsx` | Shown when `schema.members` is present AND a member has > 2 fields (or lists/derived/availability). **One member open at a time.** Closed row = 1 line (optional `Sprite`, numbered title, primary detail, short `summary`, dirty/proposed mark). Open member renders groups in `schema.members.groups` order. Games with 1–2 values per member stay flat and simple as today. |
| `OrderedListField` | `src/outcome/OrderedListField.tsx` | Numbered places (`1.`, `2.`, …) on matte stone. Reuses existing `SearchableList` (kbui `Combobox` with `detail` subtitle line) or `Select` (`<= 15` items). Add, remove, and reorder via **keyboard** (Move up / Move down buttons with `ActionTooltip` + `Alt+ArrowUp`/`Alt+ArrowDown`) AND **pointer drag** (clear drop line; jumps cleanly with reduced motion). |
| `BitsetField` | `src/inspector/fieldRenderers.tsx` | Compact group of kbui `Switch` controls for declared `BitFlagSpec` entries; shows selected count and inline error when below `min_selected`. |
| `ScaledIntBox` | `src/inspector/fieldRenderers.tsx` | kbui `NumberField` on `0..=display_max`; restores exact `base` raw value when set back to baseline display value; if `display === null`, shows raw value in a quiet read-only note without guessing. |
| `AvailabilityRow` | `src/outcome/ValueRow.tsx` | `can_be_stored`: matte stone row with muted label, plain `reason`, and (PR 5) outlined kbui `Button` showing `enable_action.label` + `impact` preview. `not_stored`: recessed matte-stone row with plain `reason` (never sentences on resin; `sealed` reserved strictly for optional short read-only cast value chips). **Never clear glass** (clear means agent). |
| `DerivedSection` | `src/outcome/DerivedSection.tsx` | Sits apart, quieter, on recessed matte stone inside a member or record (sentences and links stay on stone per `docs/design-language.md`). Updates live in Now & After (highlighting changed derived values). Lists plain `reason` and clickable `decided_by` links (`Field` focuses that row; `Record` triggers cross-record jump). |
| Cross-record jump | `src/inspector/SchemaInspector.tsx` | Clicking a `link_schema` / `ValueOrigin::Record` / `DerivedListItem.target` button pushes `{ schema_id, entity_id, draft }` onto an in-memory return stack and opens the target record with a `"← Back to <name>"` bar that restores the caller's unsaved edits untouched. |

**Accessibility & responsive checks:**
- Works at **390 px** width with zero horizontal scrolling (controls wrap cleanly; closed member rows truncate summary cleanly with ellipsis).
- **Keyboard-only:** full Tab/Shift+Tab navigation, Enter/Space toggles accordion, `Alt+ArrowUp`/`Alt+ArrowDown` or button controls reorder lists, Escape closes popovers and restores focus.
- **Screen reader:** `aria-expanded` / `aria-controls` on member triggers, `aria-live="polite"` announcements on reorder and settled derived updates, verb-led `ActionTooltip` on icon buttons, no native `title` hints, no color-only status.

---

## Agent Tools & Guidance Plan (A1)

- `entity_get` and `change_preview` return `availability` and `derived` on every record, giving built-in and outside MCP agents the exact same three honest states and Now/After worked-out values that screens draw.
- `entity_names` adds optional `query`, `offset`, and `limit` plus `NameEntry.detail` so agents can search long lists (300–400+ choices) in a few tokens instead of dumping entire tables.
- Update `src-tauri/src/agent/guidance.rs` (concise, following `docs/agents/writing-guide.md`):
  - Check `availability` before editing: do not write `not_stored` fields; for `can_be_stored` fields, either use the declared `enable_action` (when present) or explain the `reason`.
  - Use `entity_names` with `query` to find IDs in long lists.
  - For `scaled_int` values, send `{"display": N}` without `raw` so Cartridge computes the minimal raw value cleanly.
  - Mention worked-out (`derived`) changes in `change_preview` when relevant to the request.

---

## Proof of Generality (G1)

Two clean-room, non-Gen-3 adapters in `src-tauri/tests/made_up/` prove zero game assumptions in `runtime/`, `mcp/`, or `src/`:
1. **`crew.rs`:** A vessel/squad record with growable `MemberSchema` (up to 4 members; in PR 4 grown via `count_field` before PR 5 wires `can_add`/`can_reorder` UI controls), gear in named slots, a scaled proficiency number, a certification bitset, an ordered skills list (gapless, with choice details), a worked-out stat derived from leader + gear + skills, and `CanBeStored` / `NotStored` fields.
2. **`racing.rs`:** A non-RPG driver/car record with no level, team, or stats screen: driver name, car model, ordered list of installed parts (with weight/grip details), signed handling numbers (`I8`, `I16`, `I32`, including negative values), a 1-bit pit-limiter `Bool` in a 16-bit word, and a worked-out lap balance.

Both run end-to-end in `src-tauri/tests/adding_a_game.rs` (`match_rom` -> `entity_schemas` -> `entity_get` -> `entity_names` -> `change_preview` -> `entity_propose` -> `proposal_commit` -> `rom_diff` via `locate_fields`) and render in `src/outcome/otherGames.test.tsx` with **zero edits** to `runtime/`, `mcp/`, or `src/`.

---

## Task Breakdown & Verification Matrix

| PR | Ticket | Area | Scope | Parallelism |
| --- | --- | --- | --- | --- |
| PR 4 | `CRT-121` (E1) | Adapters / SDK | `MemberSchema` + declarative member layouts in `gen3_engine.rs` (zero behavior change) | Starts immediately |
| PR 4 | `CRT-122` (E2) | Adapters / Runtime / SDK | `I32`, 16/32-bit `bits` + `Bool`, `Bitset`, `ScaledInt`, `List`, `NameEntry.detail`, single-patch merge, `locate_fields`, 3-layer limits | After `CRT-121` |
| PR 4 | `CRT-123` (E3) | Adapters / SDK | `FieldAvailability`, `DerivedValue`, Gen 3 derived traits & default moves, unstored EVs `NotStored` | After `CRT-122` |
| PR 4 | `CRT-124` (E4) | Adapters / Profile | Gen 3 profile fields (member IVs/moves/items, bag items, double battle, AI flags), name lists + details, unusual-choice notes | After `CRT-123` |
| PR 4 | `CRT-125` (S1) | UI | TS wire types/parsers, `MemberAccordion`, `ScaledInt`, `Bitset`, three-state UI | **Starts immediately (parallel with E1–E3)** |
| PR 4 | `CRT-126` (S2) | UI | `OrderedListField` (keyboard + drag), `DerivedSection`, cross-record jump keeping unsaved edits, 390 px / a11y | After `CRT-125` |
| PR 4 | `CRT-127` (A1) | Runtime / MCP | `entity_get` availability/derived, searchable/paginated `entity_names`, guidance updates | After `CRT-123` |
| PR 4 | `CRT-128` (G1) | Adapters / Tests | `crew.rs` + `racing.rs` end-to-end Rust + UI generality proof | After `CRT-124`, `CRT-126`, `CRT-127` |
| PR 5 | `CRT-052` | Adapters | GBA `FreeSpaceAllocator` & `AllocationSession` (rev-0 + current ROM empty check, guard margin, non-overlap) | Existing Draft (M3 / next) |
| PR 5 | `CRT-129` | Adapters | In-place layout upgrades (`party_has_*`) + batch `AllocationSession` repointing + shared-pointer copy-on-move + default fills | After `CRT-124`, `CRT-052` |
| PR 5 | `CRT-130` | Adapters / Docs | Evolved cross-table `verify_table_integrity` guard + `src-tauri/AGENTS.md` update + undo/checkpoint/BPS checks | After `CRT-129` |
| PR 5 | `CRT-131` | Adapters / UI | Atomic member add/remove/reorder (`order_field`) + `view_entity_with_base` + `EnableStorageAction` UI wiring | After `CRT-130`, `CRT-126` |
| PR 6 | `CRT-132` | Adapters | Facility preset sets with 6-bit EV spread math (`(u8)(510 / popcount)`, refuse 0 stats) | After `CRT-124` |
| PR 6 | `CRT-133` | Adapters / Profile | Species, moves, items, sentinel-terminated growable learnsets, per-table shape checks, `#[ignore]`d `CARTRIDGE_EMERALD_ROM` check | After `CRT-130`, `CRT-132` |
| PR 6 | `CRT-134` | Adapters / UI | Bidirectional links (`link_schema` + reverse `Shared` usage reach counts) | After `CRT-126`, `CRT-133` |
| Draft | `CRT-135` | Adapters | Out of scope: player party editing in battery save files | Later |
| Draft | `CRT-136` | Adapters | Out of scope: wild encounter table editing | Later |

### Verification Matrix
- **Backward compatibility:** Existing `party_0_lvl`/`party_0_species` tests remain editable on post-upgrade revisions; previously stored SQLite proposals remain readable and previewable against their `expected_revision` (and committable if rewound to that revision).
- **Math & invariants:** Property/unit tests for `ScaledInt` (`0..=31` round-trip, `deny_unknown_fields`, `{}` refused, unchanged raw `100` not rewritten, `raw > 255` shown raw and refused on new writes), shared-word single-`BytePatch` merge, gapless/min-len lists (depth cap 1), and `(u8)(510 / popcount)` EV spread math (`1->254, 2->255, 3->170, 4->127, 5->102, 6->85`, 0 refused).
- **Provenance & repointing:** Cross-table ledger accepts rev-0 (blocking shared-pointer in-place flag divergence and `size == 0` when `orig.size > 0`) and verified aligned non-overlapping `[[free_space]]` spans (including `0xFFFF` learnset terminators); strictly refuses aliasing, non-empty rev-0 bytes, out-of-range pointers, and pointers into other tables; shared pointers copy-on-move without mutating peers.
- **UI & a11y:** Vitest tests in `src/outcome/` and `src/inspector/` covering 1-open member accordion, 1–2 field simple fallback, keyboard + drag list reorder, Now/After derived updates, three honest states (no clear glass for unavailable), cross-record jump restoring unsaved edits, 390 px width, and reduced motion.
- **Generality:** `cargo test -p cartridge --test adding_a_game` (`crew` + `racing`) and `npx vitest run src/outcome/otherGames.test.tsx`.
- **Real ROM (opt-in only):** `#[ignore]`d `CARTRIDGE_EMERALD_ROM` tests verifying derived math and all PR 6 table shapes with zero retail names/values printed.
