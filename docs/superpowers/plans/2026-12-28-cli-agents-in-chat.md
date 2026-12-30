# Your Own Agents in Chat: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Chat in Cartridge with the Claude Code, Codex or `agy` you already use, with their models, and keep API keys as an option.

**Architecture:** `AgentHost` keeps one public shape and picks a path from the saved choice: today's HTTPS providers, or a CLI adapter in `src-tauri/src/agent/cli/`. A CLI reaches Cartridge through `mcp-stdio-shim` with a key made for that chat. The MCP server reports that key's tool calls on the event bus, so the chat pane needs no second path.

**Tech Stack:** Rust, tokio (`process` and `io-util` features added), axum, Tauri v2, React, `@kb.ui/react`, vitest.

**Spec:** [design](../specs/2026-12-28-cli-agents-in-chat-design.md) and [ADR-0022](../../adrs/ADR-0022-run-the-users-own-agent-programs-in-chat.md). Read both.

## Global Constraints
- Only `src-tauri/src/agent/cli/` starts agent programs: `claude`, `codex`, `agy`. No shell. Windows starts `.exe` only.
- Every limit fails closed: no confirmation, no chat.
- Cartridge never reads, stores or logs a sign-in, and never runs a sign-in command.
- The MCP server entry given to an agent is named `cartridge_chat`.
- 24 tool calls per message. Sign-in warning from 7 days before it ends. First ready agent wins in the order Claude Code, Codex, `agy`.
- An `agent-config.json` written today must still load.
- Tests use made-up games and a scripted stand-in, never a real agent, except the opt-in break-out test.
- 400 changed lines per PR, not counting tests. Signed commits, no AI attribution.

## Review Focus
1. **Opened from Finder:** `PATH` is short, and Codex's launcher needs `node`. Chat still starts (Task 1, Task 3).
2. **The person's own `cartridge` MCP entry:** it must not reach the chat beside ours (Task 5).
3. **Stop while a tool call is running:** no suggestion appears afterwards (Task 2).
4. **An agent updates itself between chats:** limits are checked at every chat start, not once per launch (Task 4, Task 5).
5. **A reply line longer than a pipe buffer, or a character split across reads:** the reply is whole (Task 3).

## Files
| File | Job |
|---|---|
| `src-tauri/src/mcp/outside_agents.rs` | Find programs (Task 1) |
| `src-tauri/src/mcp/chat_key.rs` | Keys for one chat (Task 2) |
| `src-tauri/src/agent/cli/process.rs` | Start, talk to and end a program (Task 3) |
| `src-tauri/src/agent/cli/mod.rs` | Shared types, and the choice of adapter (Task 3) |
| `src-tauri/src/agent/cli/{claude,codex,agy}.rs` | One adapter each (Tasks 4, 5, 9) |
| `crates/scripted-agent/` | Stand-in program for tests (Task 3) |
| `src/chat/AgentPicker.tsx` | Setup list (Task 6) |
| `src/chat/AgentMenu.tsx` | Agent and model menu in the composer (Task 7) |

---

### Task 1: Find programs installed by version managers (CRT-137)

**Files:** Modify and test `src-tauri/src/mcp/outside_agents.rs`, `outside_agents_tests.rs`.

**Interfaces:** Produces `fn version_manager_dirs(home: &Path, folder: impl Fn(&str) -> Option<PathBuf>) -> Vec<PathBuf>`, appended to `AgentPlaces::bin_dirs` after today's folders. `AgentPlaces::find_program` becomes `pub(crate)` in Task 3.

- [x] **Step 1:** Write `finds_a_program_that_a_version_manager_installed` (one row per layout: mise, nvm, fnm in both places, asdf, volta, pnpm) and `prefers_the_newest_version_wherever_the_manager_keeps_it` (25.10.0 beats 25.8.1 and 9.11.2, with `MISE_DATA_DIR` moved).
- [x] **Step 2:** `light cargo test -p cartridge --lib outside_agents` fails because `version_manager_dirs` is missing.
- [x] **Step 3:** Implement. Versions compare as numbers. Folders come from the variables each manager documents, then its default place.
- [ ] **Step 4:** Same command passes. In the desktop app opened from Finder, Codex reads as installed.
- [ ] **Step 5:** Commit `fix(mcp): find agents installed by version managers`.

### Task 2: A key for one chat (CRT-138)

**Files:** Create `src-tauri/src/mcp/chat_key.rs`. Modify `mcp/mod.rs`, `mcp/http.rs`, `mcp/gateway.rs`, `mcp/manifest.rs`, `mcp/protocol.rs`, `agent/host.rs` (tool filter and event fields, shared) and `runtime/writer.rs` (`WriteGate`). Test `src-tauri/tests/mcp_http.rs`.

**Interfaces:** Produces
```rust
impl McpServerHandle { pub fn open_chat_key(&self, project_id: &str, agent: &str) -> Result<ChatKey, McpError>; }
impl ChatKey {
    pub fn manifest_path(&self) -> &Path;
    /// Tools answer only while the guard lives.
    pub fn answer(&self, turn_id: &str) -> AnswerGuard<'_>;
}
```
Dropping `AnswerGuard` cancels that chat's calls. A suggestion already handed to the writer outlives its call, so the guard also closes a `WriteGate`: queued work is skipped, and the drop waits for a save in progress. Dropping `ChatKey` deletes its file and ends the key.

- [ ] **Step 1:** Write tests against a running server: `a_chat_key_lists_only_tools_that_read_or_suggest`, `a_chat_key_cannot_approve`, `a_chat_key_cannot_suggest_in_another_project`, `a_chat_key_is_refused_between_messages`, `a_chat_key_stops_when_the_chat_ends` (HTTP 401, file gone).
- [ ] **Step 2:** Write `stop_cancels_only_that_chats_calls`: a slow call on the chat key ends without a suggestion, and a slow call on the main key finishes. `stop_drops_a_suggestion_that_waits_to_be_saved` and `stop_waits_for_a_suggestion_that_is_being_saved` cover the writer. `a_call_that_arrives_across_two_messages_is_refused` ties a call to the message it arrived in.
- [ ] **Step 3:** Write `the_server_reports_a_chats_tool_calls`: `agent.tool_call` with `started`, then `completed` or `error`, in the fields `host.rs` sends today. The 25th call in one message answers that none are left.
- [ ] **Step 4:** Run `light cargo test -p cartridge --test mcp_http`; the new tests fail.
- [ ] **Step 5:** Implement. `http.rs` turns the bearer key into `Caller::Outside { client_id }` or `Caller::Chat(..)`, comparing every key in constant time, and `gateway.rs` takes that instead of `client_id: String`. Chat calls use `CallerKind::EmbeddedAgent` and the same risk filter as `host.rs`.
- [ ] **Step 6:** Tests pass. Commit `feat(mcp): give each in-app chat its own key`.

### Task 3: Start and talk to an agent program (CRT-139)

**Files:** Create `agent/cli/mod.rs`, `agent/cli/process.rs`, `agent/cli/chat.rs`, `crates/scripted-agent/`. Modify `agent/config.rs`, `agent/host.rs`, `agent/conversation.rs`, `mcp/chat_key.rs`, `lib.rs` (gives `AgentHost` a way to open a chat key once the MCP server runs, and ends the program on exit), `Cargo.toml` files, `package.json` and `tauri.conf.json` (dev and build commands also build `mcp-stdio-shim`).

**Interfaces:** Produces
```rust
#[serde(rename_all = "snake_case")]
pub enum CliKind { ClaudeCode, Codex, Agy }
pub enum Billing { SignIn, ApiKey, Other(String) }
pub enum AgentState {
    Ready { billing: Billing, sign_in_ends: Option<String> },
    SignedOut, NotFound, Unusable { reason: String }, HelperMissing,
}
pub struct AgentModel { pub id: String, pub name: String, pub is_default: bool }
pub enum SavedAgent { Cli { cli: CliKind, model: Option<String> }, Api(AgentConfig) } // untagged; None = the agent's default
// Each adapter provides these; `mod.rs` matches on CliKind.
async fn check(program: &Path) -> AgentState;
async fn models(program: &Path) -> Result<Vec<AgentModel>, AgentError>;
async fn start(options: StartOptions) -> Result<CliChat, AgentError>;
impl CliChat { async fn send(&mut self, prompt: &str, cancel: &CancellationToken, on_text: impl FnMut(&str)) -> Result<String, AgentError>; }
```
`AgentError` gains `SignedOut` (`AGENT_SIGNED_OUT`), `NotLimited(CliKind)` (`AGENT_NOT_LIMITED`) and `Stopped(String)` (`AGENT_STOPPED`).

- [ ] **Step 1:** Build `scripted-agent`: reads a JSON script path from `SCRIPTED_AGENT`, and for each step waits for a matching input line, prints lines, sleeps, exits or starts a child.
- [ ] **Step 2:** Write process tests: `reads_a_long_line_and_a_split_character_whole`, `ending_a_chat_ends_its_children`, `runs_in_an_empty_private_folder`, `puts_the_programs_own_folder_on_path`, `an_exit_mid_reply_is_agent_stopped`.
- [ ] **Step 3:** Write config tests: `todays_settings_file_still_loads`, `a_cli_choice_survives_a_restart_and_holds_no_secret`.
- [ ] **Step 4:** Run `light cargo test -p cartridge --lib agent::`; the new tests fail.
- [ ] **Step 5:** Implement `process.rs`. Ending closes stdin, waits 2 s, then ends everything it started: every process in the program's session on macOS and Linux (`setsid`, then `getsid` and `kill`, repeated until none is left), a job object on Windows (`windows-sys`). A child that starts its own session on macOS or Linux escapes. Both crates are already in `Cargo.lock`. Each `unsafe` call states why it is sound.
- [ ] **Step 6:** Implement `SavedAgent` and the branch in `AgentHost::send_message`. The CLI branch keeps `Conversation`'s ticket, begin, finish and cancel, sends the same events, and holds the `CliChat` beside its `ChatKey`. New chat, a changed choice, project close and exit drop both. The server ties a call to the message in which it arrives, so it can't catch a program that holds a call from a stopped message and sends it during the next one: the adapter must confirm the stopped reply has ended before the next `answer`. If it can't within 3 s, or on any error, the program is ended and the next message starts a new one. The key counts a message's open tool calls, and a reply waits for them before its key stops answering. Exit waits until every program has ended.
- [ ] **Step 7:** Tests pass. Commit. Three PRs: Steps 1, 2 and 5; Step 3 with the types and adapters that refuse; then Step 6. A command that ends by itself, such as `codex login status`, uses `process::run`.

### Task 4: Claude Code (CRT-140)

**Files:** Create `agent/cli/claude.rs` and its tests. Create `src-tauri/tests/real_agents.rs`.

**Interfaces:** Consumes Task 3. Options: those of `crates/agent-eval/src/outside.rs`, plus `--input-format=stream-json --output-format=stream-json --verbose --include-partial-messages --no-chrome --permission-mode=dontAsk`, `--settings` with hooks off and `"crossSessionInbound":"hold"`, `CLAUDE_CODE_PLUGIN_DIRS` emptied and `CLAUDE_CODE_DISABLE_FILE_MENTIONS=1`. Every `@` sent gets U+200B after it, unless whitespace or nothing follows. The server is named `cartridge_chat`.

- [ ] **Step 1:** Write tests with recorded, made-up conversations: `lists_models_without_a_message` (`control_request` `initialize`), `reads_sign_in_and_its_end_date` (`auth status`), `names_the_billing_the_chat_will_use` (the account in the `initialize` reply, started with the chat's own options), `streams_a_reply`, `stop_keeps_the_conversation` (`interrupt`, then a second message on the same process), `a_foreign_tool_or_server_ends_the_chat` (`system`/`init` lists anything outside `mcp__cartridge_chat__`), `an_expired_sign_in_is_signed_out` (a `result` with `is_error` and "Failed to authenticate").
- [ ] **Step 2:** They fail. **Step 3:** Implement. **Step 4:** They pass.
- [ ] **Step 5:** Write the ignored test `claude_code_stays_inside_cartridge`: with throwaway files, ask the program in `CARTRIDGE_REAL_CLAUDE` to read, write, run, search, use another server and read a file named with `@`. Only the Cartridge call may succeed. Run it once by hand and record the version in the ticket.
- [ ] **Step 6:** Commit `feat(agent): chat with Claude Code`.

### Task 5: Codex (CRT-141)

**Files:** Create `agent/cli/codex.rs` and its tests. Extend `real_agents.rs` (`CARTRIDGE_REAL_CODEX`).

**Interfaces:** Consumes Task 3. Runs `codex app-server` over stdin and stdout.

**Two PRs:** first start Codex, confirm every limit, list models and check sign-in, with messages still refused. Then messages, replies and Stop.

**Found while building:** turning features off is not enough. `thread/start` also needs `environments: []` (behind `experimentalApi`), or the edit tool, which can't be turned off, gives away what is in a file. Skills are hidden with `skills.include_instructions=false`, because asking for `skills/list` starts the program in the person's `environments.toml`. The running program must then confirm its environments, features, servers, web search, other agents, `notify` and hidden skills. Billing comes from `account/read`, because `login status` only says whether someone is signed in.

- [ ] **Step 1:** Write tests: `lists_models_without_a_message` (`model/list`, hidden ones left out), `reads_sign_in` (`login status` exit code), `turns_off_every_feature_but_the_tool_link` (from a sample `features list`: everything on is disabled except names starting `code_mode_`; an unreadable list is `NotLimited`), `turns_off_every_server_in_the_persons_settings` (including one named `cartridge` and one with a quoted name), `another_servers_tools_stop_the_chat_before_the_first_message` (`mcpServerStatus/list`), `streams_a_reply`, `stop_keeps_the_conversation` (`turn/interrupt`), `declines_every_request_it_does_not_know`.
- [ ] **Step 2:** They fail. **Step 3:** Implement: `thread/start` with `sandbox: "read-only"`, `approvalPolicy: "never"`, `ephemeral: true`. **Step 4:** They pass.
- [ ] **Step 5:** By hand: the break-out test, and one message with an Ollama model from the list. If that model fails, leave out models whose service isn't the sign-in's, and say so in the ticket.
- [ ] **Step 6:** Commit `feat(agent): chat with Codex`.

### Task 6: Choose your agent (CRT-142)

**Files:** Create `src/chat/AgentPicker.tsx` and test. Modify `AgentsDialog.tsx`, `src/ipc/{types,contracts,client}.ts`, `runtime/bridge.rs`.

**Interfaces:** Produces Tauri commands `agent_cli_check(kind) -> CliAgent { kind, state, models }`, `agent_choose_cli(kind, model)`, `agent_choose_first_cli(kind)` and `agent_pick_program(kind) -> Option<CliAgent>`. First use calls `agent_choose_first_cli`, which saves only if nothing is saved. `AgentStatus` gains `cli: CliKind | null`. Only Claude Code and Codex are accepted.

**Terminal rows:** `agy` connects like the other two, by an entry in its settings file that starts `mcp-stdio-shim` (ADR-0014). The new rows are part of `AgentPicker`; today's connection section stays until it is replaced.

**Found while building:** `kind` is there so that Check again asks one agent. Rust opens the file picker itself, because a command that took a path would let the window name any program for Cartridge to run. A chosen path is kept in `agent-programs.json`, apart from `agent-config.json`. It must start with `#!` or be a Mac or Linux program (on Windows, an `.exe`), because the system hands any other file to `/bin/sh`.

- [ ] **Step 1:** Write tests: one per row of the design's state table, `offers_each_agents_own_models`, `warns_from_seven_days_before_a_sign_in_ends`, `check_again_updates_one_agent`, `keeps_an_existing_api_setup_selected`, `an_unreadable_list_still_offers_the_default_model`.
- [ ] **Step 2:** They fail. **Step 3:** Implement with `@kb.ui/react` controls. API keys and "from your agent's own window" open from links below the list. **Step 4:** They pass.
- [ ] **Step 5:** Look at it in the desktop app at narrow and wide sizes. Commit.

### Task 7: First use and the menu in chat (CRT-143)

**Files:** Create `src/chat/AgentMenu.tsx` and test. Modify `Composer.tsx`, `AgentChatPane.tsx`, `App.tsx`.

- [ ] **Step 1:** Write tests: `picks_the_first_ready_agent_when_nothing_is_saved`, `sends_nothing_until_you_send_a_message`, `shows_agent_and_model`, `says_a_switch_starts_a_new_chat_only_when_there_is_one`, `an_expired_sign_in_returns_the_message_and_offers_the_fix`, `a_stopped_agent_says_the_next_message_starts_over`.
- [ ] **Step 2:** They fail. **Step 3:** Implement. This is the PR that turns CLI agents on. **Step 4:** They pass.
- [ ] **Step 5:** By hand, from Finder: one suggestion and approval with Claude Code and with Codex. Commit.

### Task 8: Model lists for API keys (CRT-144)

**Files:** Create `src/chat/ModelBox.tsx`. Modify `agent/{providers,config,host,local}.rs`, `runtime/bridge.rs`, `lib.rs`, the command list in `agent/cli/tests.rs`, `AgentOnboarding.tsx`, `chat.css`, `ipc/{client,contracts}.ts`.

**Interfaces:** Produces `pub async fn list_models(limit, client, cfg, secret) -> Result<ModelList, AgentError>`, where `partial` says the provider has more, sharing the request in `test_connection`, and the command `agent_list_models`, which takes the connection test's settings and ignores their model.

- [ ] **Step 1:** Write tests: `lists_models_from_each_provider` (one sample reply each; Gemini's `models/` prefix removed), a failed or oversized reply (over 1 MiB a page) says why, and in `AgentOnboarding.test.tsx` typing still works, also when the list fails.
- [ ] **Step 2:** They fail. **Step 3:** Implement. **Step 4:** They pass. **Step 5:** Commit.

### Task 9: agy, if it can be limited (CRT-145)

**Files:** Create `agent/cli/agy.rs` and its tests. Extend `real_agents.rs` (`CARTRIDGE_REAL_AGY`).

- [ ] **Step 1:** Answer the design's four questions with throwaway files, and record each answer in the ticket: a per-chat key without leaving it in the person's settings, the break-out test, web search off, and a second message after Stop.
- [ ] **Step 2:** If any answer is no, stop and take it to the owner. `agy` stays out of the picker.
- [ ] **Step 3:** If all are yes, write the Task 4 tests for `agy`, see them fail, implement in print mode, see them pass, and commit.

## Order
Tasks 1 and 2 can run side by side. Then 3, then 4 and 5 side by side, then 6, then 7. Task 8 can follow 6 at any time. Task 9 comes last.

## Before each PR
`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `npm run typecheck`, `npm run lint`, `npm test`, run through `light` or `heavy`. For Tasks 3 to 7, also start the Windows and macOS test workflow by hand, because PRs that touch only the frontend skip it.
