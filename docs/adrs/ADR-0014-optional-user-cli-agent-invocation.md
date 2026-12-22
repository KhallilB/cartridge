# ADR-0014: Optional read-only probe of user-installed agent CLIs

## Status
Accepted (2026-12-22)

## Context
Users often connect external agent CLIs (`claude`, `codex`, `agy`) using existing subscription logins instead of API keys. Previously, Cartridge could not verify whether those CLIs were installed, executable from the desktop app's environment, or registered in local MCP config files—leaving users to debug broken setups in a terminal.

ADR-0001 bans bundled sidecars and long-lived external helper processes. Checking a user-installed CLI's `--version` on demand is not a bundled sidecar, but it still crosses a process boundary and needs an explicit rule.

## Decision
Cartridge may run short-lived, read-only `--version` probes against allowlisted user-installed agent CLIs (`claude`, `codex`, `agy`) strictly from Tauri UI commands to report install status, execute permission, MCP registration state, and a recommended fix.

Enforcement:
- Only `mcp::cli_probe` invokes those three allowlisted executable names using `Command::new(resolved_path)` with fixed `["--version"]` arguments and no shell interpolation.
- Each probe enforces a 2-second timeout and kills the child on expiry.
- The command (`mcp_check_cli_agents`) is Tauri-only and never registered in the MCP tool registry.
- No CLI binaries are bundled, downloaded, or kept running as sidecars.

## Options considered
- **Option A (Chosen):** Bounded, allowlisted `--version` probe plus local config inspection in Rust. Proves Cartridge actually has OS execute permission and gives exact fixes without spawning persistent processes.
- **Option B (Rejected):** Config-file inspection only. Misses missing binaries, stripped Finder `PATH`, and `PermissionDenied` errors.
- **Option C (Rejected):** Unbounded shell calls (`sh -c`). Introduces command-injection surface and violates fail-closed design.

## Consequences
- Adds a small platform-aware binary lookup (checks `PATH` plus common macOS/Homebrew/user-local directories).
- Reports CLI availability and permission errors clearly, with a concrete one-line fix per state.
- Does not yet execute full agent turns via CLI subprocesses (that would require a separate ADR for tool-sandboxing and streaming contracts).

## Soundness boundary
A passing `--version` check proves the binary exists and Cartridge can execute it. It does not prove the user's subscription login is active or that the external CLI has network access to its upstream model provider.

## Threat model
Defends against shell injection (no shell, allowlisted names only, fixed args), hung GUI threads (2-second timeout + kill), and MCP privilege escalation (Tauri-only command, inaccessible to MCP clients). Does not protect against a malicious binary placed by the user at the resolved `claude`/`codex`/`agy` path.

## Non-goals
- Bundling or auto-installing `claude`, `codex`, or `agy`.
- Spawning long-lived CLI sidecar daemons.
- Running full agent chat turns through CLI subprocesses without a follow-up ADR.

## Revisit if
Cartridge adds optional in-app agent turns backed by user-installed CLIs (`claude -p` / `codex exec`), which requires a dedicated sandboxing and tool-restriction ADR.

## Adoption
Implemented in `src-tauri/src/mcp/cli_probe.rs` and surfaced in `src/mcp/McpConnectionPanel.tsx`.

## Validation
- **Planned:** `cargo test -p cartridge --lib mcp::cli_probe`, `npm run lint`, `npm run typecheck`, targeted Vitest suites.
- **Executed:** Pending verification in this branch.

## Links
- [ADR-0001](ADR-0001-tauri-pure-rust-in-process.md) — Tauri v2 + pure-Rust in-process backend over Electron + sidecars
- [ADR-0005](ADR-0005-external-mcp-clients-over-embedded-llm.md) — External MCP clients
- [ADR-0007](ADR-0007-in-app-agent-chat-and-onboarding.md) — In-app interactive agent chat and onboarding
