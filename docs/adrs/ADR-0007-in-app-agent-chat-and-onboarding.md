# ADR-0007: In-App Interactive Agent Chat and Provider Onboarding

## Status
Accepted (2026-12-18). Supersedes [ADR-0005](ADR-0005-external-mcp-clients-over-embedded-llm.md).

## Context
[ADR-0005](ADR-0005-external-mcp-clients-over-embedded-llm.md) deferred in-app agent chat to post-MVP and required users to configure external MCP clients (`agy`, `Claude Code`, `Codex CLI`) in a separate window. In practice, splitting conversation and interactive ROM editing across two windows breaks the core iterate-and-approve loop: users want to connect their preferred agent provider during onboarding, chat inside Cartridge, and act directly on clear-glass proposals, reloads, and checkpoints inline without terminal setup.

## Decision
Run an in-process Rust agent host (`src-tauri/src/agent/`) backed by direct HTTPS provider adapters (Anthropic, OpenAI, Gemini, or local OpenAI-compatible endpoints) with credentials stored in the OS keychain, paired with an interactive in-app chat pane in the React WebView. All agent tool calls execute through the same single-writer `CommandRegistry` with mandatory local approval before any ROM mutation. External loopback `/mcp` and `mcp-stdio-shim` remain supported as an optional power-user interface; no external CLI sidecars are spawned.

## Options considered
- **In-process Rust provider adapters + OS keychain onboarding + in-app interactive chat (Chosen):** Preserves [ADR-0001](ADR-0001-tauri-pure-rust-in-process.md) (zero sidecars), keeps one window for chatting and acting on clear-glass `CastValue` diffs / Approve / Reject / Seat & Reload / Checkpoint rewind, and lets users pick their preferred provider during onboarding.
- **Spawning external agent CLIs (`claude`, `codex`, `agy`) as subprocesses (Rejected):** Violates [ADR-0001](ADR-0001-tauri-pure-rust-in-process.md)'s zero-sidecar boundary and breaks across CLI version/auth prompt changes.
- **External MCP clients only (Superseded — ADR-0005):** Leaves chat outside the app, forcing context-switching and manual MCP config before first use.

## Consequences
- Cartridge owns provider HTTP clients, streaming tool-call framing, and OS keychain credential lifecycle in Rust.
- Users bring their own API key (or local OpenAI-compatible server URL) during onboarding; manual editing remains 100% functional offline without configuring an agent.

## Soundness boundary
Cartridge enforces local approval, schema bounds, and revision CAS on every tool call, but cannot control upstream LLM latency, rate limits, or model output quality.

## Threat model
Defends against API keys leaking into SQLite, logs, or WebView state (keys stay in OS keychain and Rust memory only), silent ROM mutations without user approval, and unauthorized LAN access. Does not defend against a compromised upstream model provider.

## Non-goals
- Bundling local LLM weights or an inference runtime inside the Cartridge binary.
- Storing plaintext API keys in SQLite or project files.
- Allowing unrestricted shell or arbitrary filesystem tool execution from the chat loop.

## Revisit if
Provider adapter maintenance exceeds ~15% of sprint capacity or users primarily request OAuth-only IDE agent bridges that cannot expose a standard HTTP API.

## Adoption
Owned by `src-tauri/src/agent/` (`CRT-039`) and `src/chat/` (`CRT-040`).

## Validation
- **Planned:** Mock-provider integration tests in `CRT-039` proving keychain isolation, streaming tool calls through `CommandRegistry`, and zero unapproved ROM writes; React component tests in `CRT-040` proving inline clear-glass proposal approval and cancellation.
- **Executed:** None yet (Pending M2/M3 implementation).

## Links
- Supersedes [ADR-0005](ADR-0005-external-mcp-clients-over-embedded-llm.md)
- [ADR-0001](ADR-0001-tauri-pure-rust-in-process.md)
- [ADR-0002](ADR-0002-single-mutation-authority-and-sqlite-blobs.md)
- [CRT-039](../../.waveboard/tasks/CRT-039.md), [CRT-040](../../.waveboard/tasks/CRT-040.md)
- Partly replaced by [ADR-0022](ADR-0022-run-the-users-own-agent-programs-in-chat.md): the chat may start the user's own agent programs.
- Amended by [ADR-0019](ADR-0019-paired-phone-over-private-networks.md): a paired phone may approve changes and connect over private networks.
