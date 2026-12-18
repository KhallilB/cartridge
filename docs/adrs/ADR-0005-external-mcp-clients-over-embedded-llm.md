# ADR-0005: External MCP Clients Over Embedded LLM Host for MVP

## Status
Superseded by [ADR-0007](ADR-0007-in-app-agent-chat-and-onboarding.md) (2026-12-18). Originally Accepted (2026-12-15).

## Context
Building an embedded in-app chat host with BYO-key keychain storage, provider adapters, and streaming tool loops duplicates capabilities already provided by `agy`, `Claude Code`, and `Codex CLI`, while adding weeks of non-differentiating work to a solo MVP.

## Decision
Expose Cartridge's agent interface exclusively via MCP—authenticated loopback Streamable HTTP (`/mcp`) for `agy` and `mcp-stdio-shim` for stdio-only clients (`Claude Code`, `Codex CLI`)—and defer any embedded LLM provider host to post-MVP. Exempts nothing in MVP; all agent actions flow through `CommandRegistry` with local UI approval.

## Options considered
- **External MCP clients only (`agy`, `Claude Code`, `Codex CLI`) (Chosen):** Zero LLM provider maintenance, works with the user's existing CLI/IDE, and lets Cartridge focus on `Follow Agent` UX and inline approvals.
- **Embedded BYO-key AI chat host in MVP (Rejected):** Duplicates MCP clients and requires OS keychain, prompt, and provider-adapter maintenance.

## Consequences
- Users must have `agy`, `Claude Code`, `Codex CLI`, or another MCP client installed to use AI-assisted editing (manual editing remains 100% standalone).

## Soundness boundary
Cartridge's runtime enforces local approvals and path/revision boundaries, but cannot control what a user-configured external MCP client sends to its upstream LLM provider.

## Threat model
Defends against unauthenticated LAN access (`127.0.0.1` + bearer token only), silent mutations without local approval, and runaway agent emulator input (revoked immediately on human input).

## Non-goals
- Shipping an embedded LLM chat panel or API key manager in MVP.
- Bundling local inference weights (e.g., Ollama) inside Cartridge.
- Allowing unrestricted shell or filesystem MCP tools.

## Revisit if
Early alpha users cannot configure external MCP clients reliably and demand a built-in zero-config chat pane.

## Adoption
Owned by `src-tauri/src/mcp/` and `crates/mcp-stdio-shim/` (`CRT-007`, `CRT-011`, `CRT-013`).

## Validation
- **Planned:** `CRT-007` integration tests for Streamable HTTP (`/mcp`) and `mcp-stdio-shim`.
- **Executed:** None yet (pre-M0).

## Links
- [Cartridge MCP Skill](../../.agents/skills/cartridge-mcp/SKILL.md)
