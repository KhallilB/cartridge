# Record Outcomes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Show what a record's values mean and what changing them looks like, before and after, the same way in the Records panel and the agent's chat card.

**Architecture:** The adapter turns a record into a `RecordView` (names, limits, outcome) from any version of the game. A read-only `change_preview` command stages edits with the existing code, patches its own buffer, and returns the view before and after. One React block, `RecordChange`, draws that for both places.

**Tech Stack:** Rust (serde, toml, tokio, Tauri v2), React 19, TypeScript, `@kb.ui/react` 0.15, Vitest.

**Spec:** `docs/superpowers/specs/2026-12-22-record-outcomes-design.md`. The clickable reference for layout is `wireframes/record-outcomes/` (untracked, never committed).

## Global Constraints

- Only `src-tauri/src/runtime/` changes project state. `change_preview`, `entity_names` and `rom_pictures` change nothing.
- `src-tauri/src/sdk/` depends only on `serde` and `std`.
- No Pokémon or Gen 3 names, numbers or layouts in `runtime/`, `mcp/`, `agent/` or `src/`. They go in `profiles/*.toml`.
- No retail art, text or ROMs in the repository. Tests use made-up fixtures.
- A failed name or picture check turns off that link only. It never fails `match_rom` or an edit.
- No non-test `.unwrap()`/`.expect()`, `HashMap`/`HashSet`, or direct slice indexing on ROM bytes.
- After updates within 150 ms of the last change, on a real Emerald 1.0 file.
- Copy, exactly: "Select anything to change it", "Now", "After", "Before", "Technical details", "Can't show this yet", "Approve with edits".
- Comments: one line inline, three lines at most for a doc comment.
- Commits: Conventional Commits, `git commit -S`, no AI attribution. PRs under 400 production lines.
- Branches are cut from a freshly fetched `origin/main` in their own worktree. Run `git submodule update --init --recursive` there first.

## Review Focus

1. **Shrinking a party after editing its last member:** the removed member's edit is dropped, and Save works. (Task 10)
2. **Two choices with the same name** (class 5 and 48 are both Cooltrainer): each is told apart by its number, and picking one saves that one. (Tasks 3, 6)
3. **A record that already breaks its own limits** (trainer 0 has a party of 0, minimum 1): it opens, and its other values can still be saved. (Task 6)
4. **A suggestion covering 100 records:** the card opens folded, and the reply stays under 1 MiB or says why not. (Tasks 8, 11)
5. **The preview fails while the edit is valid:** After says "Can't show this yet" and Save still works. (Task 10)

## Pull requests

| PR | Tasks | Useful alone because |
| --- | --- | --- |
| 1 | 1 | The decision is reviewable before code |
| 2, 3 | 2–4, 5 | Agents read names instead of numbers |
| 4 | 6 | Records shows names in compact rows |
| 5, 6 | 7–8, 9 | Agents can preview; suggestions keep their detail |
| 7, 8 | 10, 11–12 | Before and after in Records and chat |
| 9, 10 | 13, 14 | Pictures. The feature is finished here |
| 11 | 15–16 | Unknown games get bytes before and after |

## File map

| File | Responsibility |
| --- | --- |
| `src-tauri/src/sdk/view.rs` (new) | `RecordView`, `Outcome`, notes, names, pictures as plain types |
| `src-tauri/src/adapters/gen3/names.rs` (new) | Name lists: profile config, decoding, shape check |
| `src-tauri/src/adapters/gen3/outcome.rs` (new) | Views, limits, outcome and notes from a profile |
| `src-tauri/src/adapters/gen3/pictures.rs` (new) | Picture sets: profile config, shape check, decoding |
| `src-tauri/src/adapters/gba_codec.rs` (new) | LZ77, BGR555 and 4bpp, moved from `gen3/map.rs` |
| `src-tauri/src/runtime/preview.rs` (new) | `change_preview` |
| `src-tauri/src/runtime/pictures.rs` (new) | `rom_pictures` binary Tauri command |
| `src-tauri/src/agent/guidance.rs` (new) | The one shared guidance text |
| `src/outcome/model.ts` (new) | Types and parsers for views and previews |
| `src/outcome/usePreview.ts`, `useNames.ts`, `usePictures.ts` (new) | Reading, ordering and caching |
| `src/outcome/ValueRow.tsx`, `ValueRows.tsx`, `Result.tsx`, `RecordChange.tsx`, `outcome.css` (new) | The shared block |
| `src/inspector/SchemaInspector.tsx`, `src/approvals/ProposalCard.tsx` | Use the shared block |

---

### Task 1: ADR and design language

**Files:**
- Create: `docs/adrs/ADR-0016-profiles-describe-record-outcomes.md`
- Modify: `docs/adrs/README.md`, `docs/design-language.md`
- Add: the design and this plan under `docs/superpowers/`
- Create: tickets with `waveboard task create`, one per PR above

- [ ] **Step 1:** Use `architecture-decision-gate`, then `adr-writer`. One commitment: *profiles declare what a record's values point to and add up to, and adapters return it as a view that screens only draw.* It extends ADR-0003 and fits ADR-0010. Options to record: the three in the spec's "How the before and after is created". Name the format changes: `name_lists`, `picture_sets`, field `bits`/`names`/`picture`/`group`, table `outcome`/`notes`, and the optional `edits` on stored suggestions. Say that link kinds, picture formats and outcome parts can be added later, and check the wording against "Room for the map work" in the spec. Making map events editable is a separate decision.
- [ ] **Step 2:** In `docs/design-language.md`, make the three changes under "Design language changes" in the spec, and add Popover and Combobox to the Components table.
- [ ] **Step 3:** Create the tickets with dependencies in PR order. Run `waveboard task check --all --allow-blocked-drafts`. Expected: no errors.
- [ ] **Step 4:** Commit `docs(adr): let profiles describe record outcomes`.

---

### Task 2: View types in the SDK

**Files:**
- Create: `src-tauri/src/sdk/view.rs`
- Modify: `src-tauri/src/sdk/{mod,schema,game}.rs`, `src-tauri/src/adapters/gen3/map.rs` (`ro`), `gen3/events.rs`, `gen3_engine.rs` (descriptor literals)
- Test: `src-tauri/src/sdk/tests.rs`

**Interfaces — Produces:**

```rust
// schema.rs — FieldDescriptor gains `#[serde(default)] pub display: FieldDisplay`
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FieldDisplay {
    pub short_label: Option<String>,
    pub group: Option<String>,
    pub member: Option<u8>,      // which outcome member this value belongs to
    pub names: Option<String>,   // name list id
    pub picture: Option<String>, // picture set id
    pub technical: bool,
}

// view.rs — all derive Debug, Clone, PartialEq, Eq, Serialize, Deserialize
pub struct NameEntry { pub value: u32, pub name: String }
pub struct FieldLimit { pub min: Option<u64>, pub max: Option<u64>, pub reason: Option<String> }
pub struct OutcomePart { pub text: String, pub field: Option<String> }
pub struct OutcomePicture { pub set: String, pub id: u32, pub label: String, pub field: Option<String> }
pub struct OutcomePiece { pub picture: Option<OutcomePicture>, pub title: OutcomePart, pub details: Vec<OutcomePart> }
pub struct Outcome { pub main: OutcomePiece, pub members: Vec<OutcomePiece> }
pub struct FieldOffer { pub label: String, pub value: FieldValue }
pub struct OutcomeNote { pub field: String, pub text: String, pub offer: Option<FieldOffer> }
pub struct RecordView {
    pub record: EntityRecord,
    pub names: BTreeMap<String, String>,
    pub limits: BTreeMap<String, FieldLimit>,
    pub outcome: Option<Outcome>,
}
pub struct Picture { pub width: u16, pub height: u16, pub rgba: Vec<u8> } // no serde: never JSON

// game.rs — GameAdapter, all with defaults so existing adapters compile
fn name_list(&self, rom: &[u8], list: &str) -> Result<Vec<NameEntry>, AdapterError>; // default: UnknownNameList
fn view_entity(&self, rom: &[u8], schema_id: &str, id: &EntityId) -> Result<RecordView, AdapterError>; // default: read_entity, rest empty
fn notes(&self, rom: &[u8], before: &EntityRecord, after: &EntityRecord) -> Vec<OutcomeNote>; // default: empty
fn picture(&self, rom: &[u8], set: &str, id: u32) -> Result<Picture, AdapterError>; // default: UnknownPicture
fn stage_each_with_base(&self, rom: &[u8], edits: &[StagedEdit], base: Option<BaseProvenance<'_>>)
    -> Result<Vec<Result<Vec<BytePatch>, AdapterError>>, AdapterError>; // default: loops stage_edit_with_base
// AdapterError gains UnknownNameList(String) and UnknownPicture { set: String, id: u32 }
```

- [ ] **Step 1: Write the failing tests** in `sdk/tests.rs`, using the file's existing non-Pokémon adapter:

```rust
#[test]
fn an_adapter_without_views_still_answers() {
    let view = adapter.view_entity(&rom, "pilots", &"0".into()).expect("view");
    assert_eq!(view.record, adapter.read_entity(&rom, "pilots", &"0".into()).expect("read"));
    assert!(view.names.is_empty() && view.limits.is_empty() && view.outcome.is_none());
    assert_eq!(adapter.name_list(&rom, "nope"), Err(AdapterError::UnknownNameList("nope".into())));
}

#[test]
fn descriptors_saved_before_display_hints_still_open() {
    let old = r#"{"name":"hp","label":"HP","field_type":{"kind":"u8"},"constraints":{"min":null,"max":null,"readonly":false}}"#;
    let field: FieldDescriptor = serde_json::from_str(old).expect("old descriptor");
    assert_eq!(field.display, FieldDisplay::default());
}

#[test]
fn staging_each_edit_keeps_the_good_ones() {
    let staged = adapter.stage_each_with_base(&rom, &[good, bad], None).expect("rom is fine");
    assert!(staged[0].is_ok() && staged[1].is_err());
}
```

- [ ] **Step 2:** Run `cargo test -p cartridge --lib sdk::`. Expected: does not compile, `view_entity` not found.
- [ ] **Step 3:** Add the types and defaults. A whole-ROM error (`DowngradedToLayer1`) from `stage_each_with_base` is the outer `Err`. Use `display: FieldDisplay::default()` in existing literals.
- [ ] **Step 4:** Run `cargo test -p cartridge --lib`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(sdk): add record views with names, limits and outcomes`.

---

### Task 3: Name lists from the profile

**Files:**
- Create: `src-tauri/src/adapters/gen3/names.rs`
- Modify: `src-tauri/src/adapters/gen3/mod.rs`, `gen3_engine.rs`, `src-tauri/profiles/pokemon-emerald-en-1.0.toml`

**Interfaces — Produces:**

```rust
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameListConfig {        // exactly one of `table` or `labels`
    pub table: Option<NameTable>,
    pub labels: Option<Vec<String>>,
    #[serde(default)]
    pub title_case: bool,
}
pub struct NameTable { pub offset: usize, pub stride: usize, pub count: usize }
pub(crate) fn raw_name(rom: &[u8], cfg: &NameListConfig, value: u32) -> Option<String>; // the game's capitals
pub(crate) fn shown_name(rom: &[u8], cfg: &NameListConfig, value: u32) -> Option<String>; // title case, no number
pub(crate) fn list_names(rom: &[u8], cfg: &NameListConfig) -> Result<Vec<NameEntry>, AdapterError>; // repeats numbered
```

`Gen3Profile` gains `#[serde(default)] pub name_lists: BTreeMap<String, NameListConfig>`. `ProfileField` gains optional `short_label`, `group`, `names`, `picture`, and `technical` (default false). `PartyLayout` gains optional `group`, `species_names`, `species_picture`. `validate_profile` rejects a field naming an unknown list, and a table outside `rom_size`.

Profile values:

```toml
[name_lists.trainer_classes]
table = { offset = 0x30FCD4, stride = 13, count = 66 }
title_case = true

[name_lists.species]
table = { offset = 0x3185C8, stride = 11, count = 412 }
title_case = true

[name_lists.encounter_music]
labels = ["Male", "Female", "Girl", "Suspicious", "Intense", "Cool", "Aqua", "Magma", "Swimmer", "Twins", "Elite Four", "Hiker", "Interviewer", "Rich"]

[name_lists.gender]
labels = ["Male", "Female"]
```

`[name_lists.trainer_pictures]` has 93 labels in the order of `TRAINER_PIC_*` in `include/constants/trainers.h`, written as plain words: "Hiker", "Aqua Grunt, male", "Breeder, female", "Cooltrainer, male", "Bird Keeper", and so on to "May (Ruby and Sapphire)".

- [ ] **Step 1: Write the failing tests** in `names.rs`. Build the bytes in the test:

```rust
#[test] fn reads_every_letter_or_none_of_the_name()
// [0x53,0x54,0x00,0xCE,0xFF] => Some("PKMN T"); [0xCD,0xB5,0xFF] => Some("S♂");
// 0xB6 => ♀, 0x1B => é, 0xB4 => ’ ; [0xC2,0xF7,0xFF] (unknown letter) => None
#[test] fn title_case_only_changes_names_in_capitals()
// "BLACK BELT" => "Black Belt"; "PKMN TRAINER" => "PKMN Trainer"; "SWIMMER♂" => "Swimmer♂";
// "POKéMANIAC" => "Pokémaniac"; "McCoy" => "McCoy"
#[test] fn repeated_names_carry_their_number()
// ["SCOUT","GUARD","SCOUT"] => "Scout (0)", "Guard", "Scout (2)"
#[test] fn a_table_with_a_name_that_never_ends_is_refused()
// one entry without 0xFF => Err; the same ROM still matches its profile and can still be edited
#[test] fn a_renamed_class_shows_its_new_name()
```

- [ ] **Step 2:** Run `cargo test -p cartridge --lib names`. Expected: FAIL to compile.
- [ ] **Step 3:** Implement. Shape check for a table: in bounds, every entry has `0xFF` within its stride, and at least one entry is not empty. Leave `decode_gen3_text` alone; editing trainer names depends on it. `PKMN` stays in capitals. The capitals test ignores `é`.
- [ ] **Step 4:** Extend `loads_builtin_emerald_profile_and_schemas`: `trainer_class.display.names == Some("trainer_classes")` and `name_lists["trainer_pictures"].labels` has 93 entries. Extend the ignored retail test: class 2 is "Hiker", 12 is "Black Belt", species 74 is "Geodude".
- [ ] **Step 5:** Run `cargo test -p cartridge --lib gen3`, then `CARTRIDGE_EMERALD_ROM=<path> cargo test -p cartridge --lib retail -- --ignored`. Expected: PASS.
- [ ] **Step 6:** Commit `feat(gen3): read class and species names from the game`.

---

### Task 4: Values stored in part of a byte

**Files:**
- Modify: `src-tauri/src/adapters/gen3_engine.rs`, `src-tauri/profiles/pokemon-emerald-en-1.0.toml`

**Interfaces — Produces:** `ProfileField.bits: Option<(u8, u8)>` (first bit, width), allowed only on `kind = "u8"`.

```toml
{ name = "encounter_music_gender", label = "Encounter Music / Gender", kind = "u8", offset = 2, length = 1, readonly = true, technical = true },
{ name = "encounter_music", label = "Encounter Music", short_label = "Music", kind = "u8", offset = 2, length = 1, bits = [0, 7], max = 13, group = "When they spot you", names = "encounter_music" },
{ name = "gender", label = "Gender", kind = "u8", offset = 2, length = 1, bits = [7, 1], max = 1, group = "When they spot you", names = "gender" },
```

The other fields: `trainer_name` ("Name"), `trainer_class` ("Class", names `trainer_classes`) and `trainer_pic` ("Picture", names `trainer_pictures`) are in group "In battle", in that order. `party_size` is in "Party". `party_flags` and `party_ptr` are technical. The party has `group = "Party"`, `species_names = "species"`; slot fields get `member = slot` and short labels "Species" and "Level", species first.

- [ ] **Step 1: Write the failing tests** on `synthetic_emerald_fixture`, with trainer 1's byte 2 set to `0x8B`:

```rust
#[test] fn music_and_gender_read_as_separate_values()       // music 11, gender 1, whole byte 0x8B
#[test] fn changing_music_keeps_gender_and_the_reverse()     // music 4 => [0x84]; gender 0 => [0x0B]
#[test] fn changing_both_makes_one_patch()                   // music 4 + gender 0 => one BytePatch, bytes [0x04]
#[test] fn the_whole_byte_can_no_longer_be_edited()          // ConstraintViolation on encounter_music_gender
#[test] fn a_value_too_wide_for_its_bits_is_refused()        // gender 2 => ConstraintViolation
#[test] fn overlapping_fields_need_separate_bits_or_a_readonly_whole() // two plain u8 at offset 2 => ProfileLoadError
```

- [ ] **Step 2:** Run `cargo test -p cartridge --lib gen3_engine`. Expected: the new tests FAIL.
- [ ] **Step 3:** Implement. Staging starts from the byte in the ROM and folds each part into one pending patch per offset. The overlap check compares bit ranges and skips readonly fields, which never make patches.
- [ ] **Step 4:** Run `cargo test -p cartridge`. Expected: PASS. Fix any test that edited `encounter_music_gender`.
- [ ] **Step 5:** Commit `feat(gen3): edit encounter music and gender separately`.

---

### Task 5: Names and limits when reading records

**Files:**
- Create: `src-tauri/src/adapters/gen3/outcome.rs`
- Modify: `gen3_engine.rs`, `src-tauri/src/runtime/entities.rs`
- Test: `gen3/outcome.rs`, `src-tauri/src/runtime/entities_batch_tests.rs`

**Interfaces:**
- Consumes: `shown_name`, `list_names`, `RecordView`.
- Produces: `Gen3Adapter` overrides `name_list` and `view_entity` (outcome still `None`). `EntityGetResponse` gains `names` and `limits`; `EntityGetBatchResponse` gains `names: Vec<BTreeMap<String, String>>` in record order. New read-only command `entity_names { project_id, list, rev? } -> { project_id, rev, list, names: Vec<NameEntry> }`.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test] fn a_party_cannot_exceed_its_own_size()
// STEVEN (1 member): limits["party_size"] == { min: 1, max: 1, reason: "1 of 1, can't grow yet" }
// MAY (2 members):   { min: 1, max: 2, reason: "Can't grow past 2 yet" }
#[test] fn an_empty_party_has_no_size_limit_to_break()       // trainer 0: { min: 0, max: 0, reason: "No party" }
#[tokio::test] async fn entity_get_answers_with_names()      // names["trainer_class"], and no key for party_0_lvl
#[tokio::test] async fn a_damaged_name_table_leaves_numbers() // names lacks trainer_class; entity_get still succeeds
#[tokio::test] async fn entity_names_lists_a_version_as_it_was() // renamed at rev 1; rev 0 keeps the old name
```

- [ ] **Step 2:** Run `cargo test -p cartridge --lib`. Expected: the new tests FAIL.
- [ ] **Step 3:** Implement. Add name tables to `synthetic_emerald_fixture` (class names at `0x0A00`, species at `0x0C00`; grow the ROM if they don't fit) with made-up names. An unknown list is `INVALID_PARAMS`.
- [ ] **Step 4:** Run `cargo test -p cartridge`. Expected: PASS, including the schema contract test in `runtime_contracts.rs`.
- [ ] **Step 5:** Commit `feat(runtime): return names and real limits with records`.

---

### Task 6: Compact, named values in Records

**Files:**
- Create: `src/outcome/{model.ts,useNames.ts,ValueRow.tsx,ValueRows.tsx,outcome.css}`
- Modify: `src/ipc/{types,contracts}.ts`, `src/inspector/{model.ts,SelectedRecord.tsx,SchemaInspector.tsx,fieldRenderers.tsx}`, `src/testing/fakeStudio.ts`, `src/ipc/client.ts` (preview client)
- Test: `src/outcome/ValueRows.test.tsx`, `src/inspector/SchemaInspector.test.tsx`, `src/ipc/contracts.test.ts`

**Interfaces — Produces:**

```ts
// model.ts mirrors Task 2 in snake_case: RecordView, Outcome, OutcomePiece, OutcomePart,
// OutcomePicture, OutcomeNote, FieldOffer, FieldLimit, NameEntry
export function parseRecordView(raw: unknown): ParseResult<RecordView>;
export function useNames(client: StudioClient | undefined, projectId: string, rev: number,
  lists: readonly string[]): ReadonlyMap<string, readonly NameEntry[]>;
export type ValueSource = "you" | "agent";
export interface ValueRowsProps {
  readonly schema: EntitySchema;
  readonly base: Readonly<Record<string, FieldValue>>;
  readonly values: Readonly<Record<string, FieldValue>>;
  readonly limits: Readonly<Record<string, FieldLimit>>;
  readonly names: ReadonlyMap<string, readonly NameEntry[]>;
  readonly memberTitles: readonly string[];
  readonly notes: readonly OutcomeNote[];
  readonly errors: Readonly<Record<string, string>>;
  readonly source: ValueSource;
  readonly only?: ReadonlySet<string>;       // the chat card lists changed values only
  readonly locked: boolean;
  readonly pointed: string | null;
  readonly onPoint: (field: string | null) => void;
  readonly onChange: (field: string, value: FieldValue) => void;
}
```

`FieldType` and `FieldValue` gain `entity_ref`, drawn as read-only text. `parseSchema` accepts a missing `display`. The fake studio gives "enemies" a "kind" field with a name list (`["Guard", "Beast", "Guard"]`) and answers `entity_names`.

- [ ] **Step 1: Write the failing tests:**

```ts
it("shows the name and keeps the number under Technical details")
it("puts the old value back from inside the control")        // button "Put kind back to Beast"
it("tells apart two choices with the same name")              // picks "Guard (2)", onChange gets value 2
it("shows an unknown number as it is")                        // value 9 => "9, Unknown", unchanged on save
it("puts a limit with one choice in the group heading")       // no control for that field
it("lets other values save when one already breaks its limit")// level 0 with min 1: edit hp, Save works
it("searches lists longer than 15 and replaces the old text") // focus selects the input's text
it("gives several members their own heading")                 // memberTitles used only when more than one
```

- [ ] **Step 2:** Run `npx vitest run src/outcome src/inspector`. Expected: FAIL.
- [ ] **Step 3:** Implement from the wireframe's `parts.tsx` and `wireframe.css`, with `--crt-*` tokens. Control by field: name list over 15 → `Combobox`; up to 15 → `Select`; plain number → `NumberField`; text, pointer, bytes, bool and enum → today's `FIELD_RENDERERS`. Keep the five kbui `Combobox` fixes in one commented block in `outcome.css`. `validateDraft` skips values equal to their baseline and uses `limits` over schema constraints.
- [ ] **Step 4:** Replace the field list and footer in `SchemaInspector`. Discard and Save appear only when something changed. Remove `CastValue` from `renderInt` if nothing else uses that path.
- [ ] **Step 5:** Run `npm run typecheck && npm run lint && npm test`. Expected: PASS.
- [ ] **Step 6:** Check the app at 280 and 380 px panel widths, by keyboard only.
- [ ] **Step 7:** Commit `feat(records): show named values in compact rows`.

---

### Task 7: Outcomes and notes

**Files:**
- Modify: `src-tauri/src/adapters/gen3/outcome.rs`, `gen3_engine.rs`, the Emerald profile

**Interfaces — Produces:** `TableDescriptor` gains `outcome: Option<OutcomeConfig>` and `#[serde(default)] notes: Vec<NoteConfig>`; `Gen3Adapter` fills `RecordView.outcome` and overrides `notes`.

```toml
[tables.trainers.outcome]
picture = "trainer_pic"
title = ["trainer_class", "trainer_name"]
title_field = "trainer_class"

[[tables.trainers.notes]]
when_changed = "trainer_class"
unchanged = "trainer_pic"
text = "Still the {name} picture."
offer = "Use {name}"
```

- [ ] **Step 1: Write the failing tests:**

```rust
#[test] fn an_outcome_names_what_each_part_is_driven_by()
// title.text is the class in the game's capitals plus the trainer name; title.field == Some("trainer_class")
// members[0].title.field == Some("party_0_species"); details == [{ "Lv 15", Some("party_0_lvl") }]
#[test] fn an_unnamed_class_leaves_just_the_trainer_name()   // damaged name table
#[test] fn a_note_offers_the_picture_most_of_that_class_use() // text and offer.value from three made-up trainers
#[test] fn a_tie_or_an_unused_class_has_a_note_without_an_offer()
#[test] fn changing_the_picture_too_removes_the_note()
```

- [ ] **Step 2:** Run `cargo test -p cartridge --lib outcome`. Expected: FAIL.
- [ ] **Step 3:** Implement. Count over the version in `rom`, leaving out the edited record. A member's picture stays `None` until Task 13. Validation rejects a config naming an unknown field.
- [ ] **Step 4:** Run `cargo test -p cartridge --lib`. Expected: PASS. In the ignored retail test, SAWYER is "HIKER SAWYER" with "Geodude", "Lv 21"; class 12 offers picture 11.
- [ ] **Step 5:** Commit `feat(gen3): describe what a trainer looks like in battle`.

---

### Task 8: `change_preview`

**Files:**
- Create: `src-tauri/src/runtime/preview.rs`, `src-tauri/src/runtime/preview_tests.rs`
- Modify: `src-tauri/src/runtime/{mod,entities}.rs`

**Interfaces — Produces:** read-only command, open to agents.

```
change_preview {
  project_id, rev?,                                  // rev defaults to the latest version
  edits: [{ schema_id, entity_id, fields }]          // 1..=100; fields may be empty
} -> {
  project_id, rev,
  records: [{ schema_id, entity_id, before: RecordView, after: RecordView | null,
              notes: OutcomeNote[], error: string | null }]
}
```

`merge_edits` becomes `pub(super)` and takes `allow_empty: bool`. `match_for_command`, `map_adapter_error` and `reject_overlapping_patches` become `pub(super)`.

- [ ] **Step 1: Write the failing tests:**

```rust
#[tokio::test] async fn after_equals_what_saving_produces()  // for each editable field: preview, propose, commit, entity_get
#[tokio::test] async fn previewing_changes_nothing()         // same revisions, proposals and blob count before and after
#[tokio::test] async fn one_bad_edit_does_not_hide_the_others() // record 1 after: Some; record 2 after: null, error set
#[tokio::test] async fn no_edits_returns_the_record_as_it_is() // after == before, notes empty
#[tokio::test] async fn a_record_without_edits_shows_what_the_others_did() // test adapter: record 2's outcome reads record 1
#[tokio::test] async fn an_older_version_can_be_previewed()
#[tokio::test] async fn a_reply_over_one_mebibyte_says_ask_for_fewer() // INVALID_PARAMS, via a test adapter with long names
#[tokio::test] async fn works_for_a_game_that_is_not_pokemon()  // test adapter: names, outcome, note
```

- [ ] **Step 2:** Run `cargo test -p cartridge --lib preview`. Expected: FAIL.
- [ ] **Step 3:** Implement in this order, which avoids copying the ROM: read the version, read every `before`, `stage_each_with_base` for records that have edits (Gen 3 refuses an empty one), reject overlaps, patch the owned buffer in place, read every `after`. Gen 3 overrides `stage_each_with_base` to verify once.
- [ ] **Step 4:** Run `cargo test -p cartridge`. Expected: PASS.
- [ ] **Step 5: Measure.** Add an ignored test that times ten previews of SAWYER on the Emerald file. Run it with `--release`. If the median is over 100 ms, keep the last verified `(rom sha, base sha)` pair in `Gen3Adapter` behind a `Mutex<Option<(String, String)>>`, and skip only the base hash and table walk for that pair. Write the numbers in the PR.
- [ ] **Step 6:** Commit `feat(runtime): preview a change without staging it`.

---

### Task 9: Suggestions keep their record edits

**Files:**
- Modify: `src-tauri/src/runtime/{writer,entities,registry,workspace}.rs`, `src/approvals/model.ts`, `src/hex/FieldChanges.tsx`, `src/approvals/ProposalReviewBar.tsx`, `src/chat/ChatProposalCard.tsx`, `src/approvals/ProposalCard.tsx`
- Test: `entities_batch_tests.rs`, `src/approvals/model.test.ts`, `src/hex/FieldChanges.test.tsx`

**Interfaces — Produces:** `ProposalPayload::BytePatches` gains `#[serde(default, skip_serializing_if = "Option::is_none")] edits: Option<Vec<StagedEdit>>`, set by `entity_batch_propose`. In TypeScript, the `entity_fields` payload becomes:

```ts
export interface RecordEdit {
  readonly schemaId: string;
  readonly entityId: string;
  readonly fields: Readonly<Record<string, FieldValue>>;
}
| { readonly kind: "record_edits"; readonly edits: readonly RecordEdit[]; readonly totalBytes: number }
```

- [ ] **Step 1: Write the failing tests:**

```ts
it("reads one record's edits stored the old way")            // schema_id + entity_id + fields => one RecordEdit
it("reads several records' edits")                            // edits: [{schema_id, id, changes}, …]
it("still opens a suggestion stored without record detail")   // byte_patches
it("lists committed changes to several records by name")      // FieldChanges
```

```rust
#[tokio::test] async fn a_batch_suggestion_keeps_each_record_and_value()
#[test] fn a_suggestion_stored_before_this_still_commits()
```

- [ ] **Step 2:** Run both suites. Expected: FAIL.
- [ ] **Step 3:** Implement. `editedFields` and the review bar loop over `edits`. The bar shows a suggestion if any edit matches the open record. Until Task 11, `ProposalCard` keeps its old rows, one set per record.
- [ ] **Step 4:** Run `cargo test -p cartridge && npm run typecheck && npm test`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(suggestions): keep record detail for several records`.

---

### Task 10: Before and after in Records

**Files:**
- Create: `src/outcome/{usePreview.ts,Result.tsx,RecordChange.tsx}` with tests
- Modify: `src/inspector/SchemaInspector.tsx`, `src/testing/fakeStudio.ts`, `src/ipc/client.ts`

**Interfaces — Produces:**

```ts
export interface PreviewRecord {
  readonly schema_id: string; readonly entity_id: string;
  readonly before: RecordView; readonly after: RecordView | null;
  readonly notes: readonly OutcomeNote[]; readonly error: string | null;
}
export type PreviewState =
  | { readonly status: "loading" }
  | { readonly status: "failed"; readonly message: string; readonly last: readonly PreviewRecord[] | null }
  | { readonly status: "ready"; readonly records: readonly PreviewRecord[] };
export function usePreview(client: StudioClient | undefined, projectId: string, rev: number,
  edits: readonly RecordEdit[], delayMs?: number): PreviewState;   // default 80
export function RecordChange(props: RecordChangeProps): JSX.Element;
// RecordChangeProps: { schema, preview: PreviewRecord, failed: string | null, values, names,
//   errors, source, only?, locked, saved, onChange }   saved => "Before" instead of "Now"
```

- [ ] **Step 1: Write the failing tests** (fake timers for `usePreview`):

```ts
it("ignores an answer to an older edit that arrives late")
it("asks once after a burst of changes")
it("shows one picture until something changes, then Now and After")
it("opens a value from the part of the result it drives")       // click title => class list open
it("highlights a value and its part from either side, by pointer and by focus")
it("keeps the last good After and says why beside the value")    // error set
it("says Can't show this yet when previewing fails, and still saves")
it("drops a removed member's edit when the party shrinks")        // edit slot 1, then size 1 => Save sends size only
it("uses the picture a note offers")                              // "Use …" button
it("announces After once it settles")                             // one polite live region
```

- [ ] **Step 2:** Run `npx vitest run src/outcome src/inspector`. Expected: FAIL.
- [ ] **Step 3:** Implement from the wireframe. The result keeps one fixed height. Unchanged parts of After are muted. Changed pictures get a frame, never a tint. With no outcome, draw only the rows. Fields missing from `after.record` are hidden and left out of the save. The result is `position: sticky` when the window is at least 720 px high, and scrolls away below that.
- [ ] **Step 4:** Run `npm run typecheck && npm run lint && npm test`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(records): show now and after while editing`.

---

### Task 11: The same block in the chat card

**Files:**
- Modify: `src/approvals/{ProposalCard,ProposalReviewBar}.tsx`, `approvals.css`, `src/chat/{ChatProposalCard.tsx,chat.css}`
- Test: `src/chat/ChatProposalCard.test.tsx`, `src/approvals/ProposalReviewBar.test.tsx`

**Interfaces:** Consumes `RecordChange`, `usePreview` (with `rev = proposal.expected_revision`) and `RecordEdit`.

- [ ] **Step 1: Write the failing tests:**

```ts
it("shows the result and only the values the agent changed")
it("follows a value changed before approving, and says Approve with edits")
it("approves edits to several records as one suggestion")   // entity_batch_propose with every record, then changes_commit
it("folds more than three records and says how many")
it("keeps the right Before and After once newer versions exist") // reads expected_revision, not the latest
it("shows plain labels and was … after approval")
it("can't be edited or approved when out of date, and says why")
it("puts the open record first when a suggestion covers others")  // review bar
```

- [ ] **Step 2:** Run `npx vitest run src/chat src/approvals`. Expected: FAIL.
- [ ] **Step 3:** Implement. Side by side from 600 px of card width with a container query; stacked below. The other suggestion kinds (whole game, checkpoint, revert) keep today's card. Pictures swap at once; approving uses the existing Fill movement on values and frames, and none with motion reduced. "Open record" stays on the card. Delete `diffRow` and its CSS.
- [ ] **Step 4:** Run `npm run typecheck && npm run lint && npm test`. Expected: PASS. Look at the card at 480 px and 740 px.
- [ ] **Step 5:** Commit `feat(chat): show a suggestion's before and after`.

---

### Task 12: Guidance for agents

**Files:**
- Create: `src-tauri/src/agent/guidance.rs`
- Modify: `src-tauri/src/agent/{mod,providers}.rs`, `src-tauri/src/mcp/protocol.rs`
- Test: `src-tauri/src/agent/provider_tests.rs`, `src-tauri/tests/mcp_http.rs`

**Interfaces — Produces:** `pub const GUIDANCE: &str`, exactly:

```text
When someone asks for a change, or what a change would look like, call change_preview, then make the suggestion. Cartridge shows them the before and after, and they can edit it before approving.
Put related changes in one suggestion.
Use the names the tools return. entity_names lists the choices. Don't guess what a number means.
Say in one sentence what will look different. Don't repeat the values on the card.
If a note or limit applies, say so.
```

- [ ] **Step 1: Write the failing tests:** `every_provider_sends_the_guidance` (Anthropic `system`; Gemini `systemInstruction.parts[0].text`; OpenAI a first message with role `system`) and `initialize_tells_outside_agents_how_to_suggest` (`result.instructions == GUIDANCE`).
- [ ] **Step 2:** Run `cargo test -p cartridge guidance`, then `cargo test -p cartridge initialize_tells`. Expected: FAIL.
- [ ] **Step 3:** Implement in `build_request` and `initialize_result`. It is not stored in the conversation history.
- [ ] **Step 4:** Run `cargo test -p cartridge`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(agent): tell agents to preview before suggesting`.

---

### Task 13: Read pictures from the game

**Files:**
- Create: `src-tauri/src/adapters/gba_codec.rs`, `src-tauri/src/adapters/gen3/pictures.rs`
- Modify: `src-tauri/src/adapters/{mod.rs,gen3/map.rs,gen3/outcome.rs,gen3_engine.rs}`, the Emerald profile

**Interfaces — Produces:** `decompress_lz77` and `decode_bgr555_palette` move unchanged, with their tests. New `pub fn decode_4bpp(tiles: &[u8], palette_rgba: &[u8], tiles_wide: usize) -> Result<Vec<u8>, AdapterError>`. `Gen3Profile` gains `#[serde(default)] picture_sets: BTreeMap<String, PictureSetConfig>`. `PictureSetConfig` is an enum tagged by `format`, with one variant for now; `Gen3Adapter` overrides `picture`.

```toml
[picture_sets.trainers]
format = "lz77_4bpp"
pictures = 0x305654
palettes = 0x30593C
count = 93
width = 64
height = 64

[picture_sets.species]
format = "lz77_4bpp"
pictures = 0x30A18C
palettes = 0x303678
count = 412
width = 64
height = 64
```

`trainer_pic` gets `picture = "trainers"` and the party gets `species_picture = "species"`.

- [ ] **Step 1: Write the failing tests** with a made-up 8×8 picture set:

```rust
#[test] fn draws_tiles_in_reading_order_with_clear_background()  // colour 0 has alpha 0
#[test] fn uses_only_the_first_frame()                            // data twice as long as one picture
#[test] fn ignores_the_size_written_in_the_table()                // table says 0x1000, data is one picture
#[test] fn an_entry_out_of_order_turns_off_the_whole_set()        // number != index => Err, names still work
#[test] fn data_shorter_than_one_picture_is_refused()
```

- [ ] **Step 2:** Run `cargo test -p cartridge --lib pictures`. Expected: FAIL.
- [ ] **Step 3:** Implement. `validate_profile` rejects a field naming an unknown set. Shape check: every entry has a ROM pointer, its number equals its index (upper half of the second word for pictures, lower half for palettes), and its data starts with `0x10`. `RecordView` includes a picture only when this check passes.
- [ ] **Step 4:** Run `cargo test -p cartridge`, then the ignored retail test, which now decodes all 93 and 412 pictures without an error. Expected: PASS. Write no image files.
- [ ] **Step 5:** Commit `feat(gen3): read trainer and species pictures`.

---

### Task 14: Pictures on screen

**Files:**
- Create: `src-tauri/src/runtime/pictures.rs`, `src/outcome/{usePictures.ts,Sprite.tsx,PicturePicker.tsx}` with tests
- Modify: `src-tauri/src/lib.rs`, `src/ipc/client.ts`, `src/outcome/{Result,ValueRow}.tsx`, `src/testing/fakeStudio.ts`

**Interfaces — Produces:**

```rust
#[tauri::command]
pub async fn rom_pictures(project_id: String, rev: i64, set: String, ids: Vec<u32>, state: State<'_, PictureReader>)
    -> Result<Response, ErrorPayload>; // 1..=128 ids
// Body, per id in order: width u16 LE, height u16 LE, then width * height * 4 RGBA bytes. 0 x 0 = unreadable.
```

```ts
// StudioClient gains: pictures?(input: { projectId: string; rev: number; set: string; ids: readonly number[] }): Promise<ArrayBuffer>
export function parsePictures(buffer: ArrayBuffer, ids: readonly number[]): ParseResult<ReadonlyMap<number, ImageData>>;
export function usePictures(client, projectId, rev, set, ids): ReadonlyMap<number, ImageData>;
export function Sprite(props: { image?: ImageData; scale: 1 | 2; label?: string }): JSX.Element;
```

- [ ] **Step 1: Write the failing tests:**

```rust
#[tokio::test] async fn one_bad_picture_does_not_spoil_the_rest()  // middle id is 0 x 0
#[tokio::test] async fn refuses_no_ids_and_more_than_128()
#[tokio::test] async fn a_game_that_is_not_pokemon_gets_pictures()  // made-up test adapter, through rom_pictures
#[test] fn agents_are_not_offered_pictures()                        // not in list_commands
```

```ts
it("rejects a reply that is cut short or has bytes left over")
it("asks once for pictures it already has")               // cache key: project, version, set, id; keeps 256
it("shows the result without a picture that can't be read")
it("chooses a picture from the grid, by pointer and by keyboard")
it("describes the picture in words")                      // "After: Black Belt"
```

- [ ] **Step 2:** Run both suites. Expected: FAIL.
- [ ] **Step 3:** Implement. `Sprite` draws to a `<canvas>` once per image with `image-rendering: pixelated`. `PicturePicker` is the wireframe's grid in a kbui `Popover`, used for a field with a `picture` and at most 100 names. Longer lists, such as species, stay searchable lists of names. Load the grid's pictures when it opens.
- [ ] **Step 4:** Run `cargo test -p cartridge && npm run typecheck && npm run lint && npm test && npm run build`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(records): show trainer and species pictures`.

---

### Task 15: Bytes before and after

**Files:**
- Create: `src/approvals/ByteChange.tsx` with a test
- Modify: `src/approvals/{model.ts,ProposalCard.tsx}`

**Interfaces — Produces:** the `byte_patches` payload gains `patches: readonly { offset: number; bytes: readonly number[] }[]`. `ByteChange` reads Now with `rom_read_region` at `expected_revision`.

- [ ] **Step 1: Write the failing tests:** `shows bytes now and after for a game Cartridge doesn't know`; `stops at 64 bytes and counts the rest` (70 bytes → "6 more bytes"); `can't be edited`.
- [ ] **Step 2:** Run `npx vitest run src/approvals`. Expected: FAIL.
- [ ] **Step 3:** Implement with `formatBytes`. Keep the existing summary sentence above it.
- [ ] **Step 4:** Run `npm run typecheck && npm run lint && npm test`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(suggestions): show bytes before and after`.

---

### Task 16: Check it on the real game

- [ ] **Step 1:** Run every command under "Verification" in `AGENTS.md`. Expected: all pass.
- [ ] **Step 2:** Open a real Emerald 1.0 file in the app. In Records, change SAWYER's class to Black Belt, use the offered picture, and save. Then ask the built-in agent to "turn Sawyer into a fighter", change its level, and approve with edits. Then undo both by restoring the original version.
- [ ] **Step 3:** Repeat both parts, the Records panel and the chat card, at 280, 380 and 480 px, by keyboard only, with motion reduced, and with WebGL off.
- [ ] **Step 4:** Time a change to After. Expected: under 150 ms. Record the number in the PR.
- [ ] **Step 5:** Report the five `Combobox` faults listed in the spec to kbui, if the owner agrees.
- [ ] **Step 6:** Delete `wireframes/record-outcomes/` and its entry in `.claude/launch.json`, if the owner agrees. Neither was ever committed.
