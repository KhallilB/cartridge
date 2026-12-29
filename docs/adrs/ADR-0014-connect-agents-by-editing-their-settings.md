# ADR-0014: Connect Outside Agents by Editing Their Settings File

## Status
Accepted (2026-12-22). Extended to `agy` on 2026-12-28 (CRT-142).

## Context
Connecting Claude Code, Codex CLI or `agy` means copying a command into a terminal ([ADR-0007](ADR-0007-in-app-agent-chat-and-onboarding.md)). A Connect button would remove that step, but it means Cartridge changes a file that another app owns. Those files can hold keys, and a running agent may save them at any time. The premise that could fail: each of them keeps reading a `cartridge` entry from these files in today's format.

## Decision
When the user presses Connect, Cartridge adds or replaces its own `cartridge` entry in that agent's settings file, and changes nothing else in it. It never runs the agent.

`src-tauri/src/mcp/connect_agent.rs` enforces this:

- Only Claude Code's `.claude.json`, Codex CLI's `config.toml` and `agy`'s `.gemini/config/mcp_config.json` can be edited, and only from the app's own window. Agents cannot call it.
- All three entries start `mcp-stdio-shim`, which reads the changing address and token itself.
- The edit is made in the text, so comments, key order and numbers stay as they were.
- A file that cannot be read as valid settings is refused and left alone.
- The new text is written to a private copy and renamed into place. The original permissions and any link are kept.
- If the file changed in the meantime, the agent's version wins and the user is asked to try again.

## Options considered
- **Edit the settings file (Chosen):** Works without running another program, and one click is enough.
- **Run `claude mcp add` or `codex mcp add` (Rejected):** Leaves the format to its owner, but starts an outside program, which [ADR-0001](ADR-0001-tauri-pure-rust-in-process.md) and [ADR-0007](ADR-0007-in-app-agent-chat-and-onboarding.md) rule out.
- **Keep only the copied command (Rejected):** No new access, but it keeps the step people get stuck on. The command stays as a fallback.

## Consequences
- Cartridge must follow changes to three settings files it does not own.
- `toml_edit` becomes a direct dependency. It was already built as part of `toml`.
- The user must restart the agent before it sees Cartridge.

## Soundness boundary
A save by the agent in the instant between the last check and the rename can still be lost. An agent that keeps its settings in memory may also write them back later without the entry. Agent settings then shows it as not connected.

## Threat model
Defends the user's settings against loss, exposure to other accounts on the computer, and changes made by an agent. It does not defend against other software already running as the user.

## Non-goals
- Removing the entry again.
- Changing any other setting of an agent.

## Revisit if
An agent changes its format, offers a supported way to register without running it, or users report lost settings.

## Adoption
Owned by `src-tauri/src/mcp/connect_agent.rs`. Ships with CRT-077.

## Validation
- **Planned:** Connect a real Claude Code and Codex CLI from the desktop app, then use a Cartridge tool from each.
- **Executed:** `cargo test -p cartridge --lib connect_agent`, covering untouched content, new and empty files, refused files, a save at the same moment, permissions and linked files. `agy` 1.5.21's format was read from a throwaway home; its entry has not been tried against the running app.

## Links
- Builds on [ADR-0001](ADR-0001-tauri-pure-rust-in-process.md) and [ADR-0007](ADR-0007-in-app-agent-chat-and-onboarding.md).
- [CRT-077](../../.waveboard/tasks/CRT-077.md)
