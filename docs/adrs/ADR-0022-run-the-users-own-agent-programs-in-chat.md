# ADR-0022: Run the User's Own Agent Programs as the Chat's Default Agent

## Status
Accepted (2026-12-28). Replaces the "no external CLI" part of [ADR-0007](ADR-0007-in-app-agent-chat-and-onboarding.md) and narrows the "no sidecars" rule of [ADR-0001](ADR-0001-tauri-pure-rust-in-process.md).

## Context
The chat needs an API key or a local model. People who already pay for Claude Code, Codex or Antigravity (`agy`) expect to use that sign-in and its models. [ADR-0007](ADR-0007-in-app-agent-chat-and-onboarding.md) rejected starting those programs because their sign-in and prompts change. All three now offer a structured way to chat, so Cartridge no longer has to read a terminal screen. The premise that could fail: each program can be limited to Cartridge's tools, and stays that way as it updates.

## Decision
Cartridge's chat starts an agent program that the user installed and signed in to, talks to it through that program's own structured interface, and offers it before API keys and local models.

- Only `src-tauri/src/agent/cli/` starts these programs, from a fixed list of three, without a shell.
- Each chat gets its own short-lived key to the MCP server. That key reaches only tools that read or suggest, and stops working when the chat ends.
- Everything outside Cartridge is turned off, except what a program needs to reach Cartridge. If Cartridge can't confirm that, or the program reports using any other tool, the chat ends.
- That key works only while a message is being answered.
- Cartridge never reads, stores or passes on a sign-in, and never runs a sign-in command.
- Nothing is bundled, downloaded or left running after the chat ends.
- `agy` stays off until it passes the same limits as the other two.

## Options considered
- **Each program's own interface (Chosen):** Claude Code's JSON stream, Codex's app server and `agy`'s print mode. Three small adapters, no extra programs.
- **Agent Client Protocol for all three (Rejected):** One adapter, but Claude Code and Codex need extra helper programs, and `agy` ignored our limits in this mode.
- **Start the program again for every message (Rejected, except `agy`):** Simple, but slower and it loses the conversation unless the program saves it to disk.
- **Keep API keys only (Rejected):** No new risk, but asks people to pay twice.

## Consequences
- Cartridge must follow changes to three interfaces it does not own.
- Codex is limited through an option it marks as experimental (`environments`). If an update drops or changes it, these chats stop until Cartridge catches up.
- The program, not Cartridge, holds the conversation. If it stops, the chat starts over.
- Two ways to run a chat must behave the same on screen.

## Soundness boundary
Limits rely on options the programs provide. A program that ignores its own options, or an organization's managed settings, can still do more than Cartridge asked for. Cartridge can check which MCP servers Codex has, but relies on Codex's own feature list for its built-in tools. Codex still reads the user's global `AGENTS.md`.

## Threat model
Defends against an agent, or text inside a game, using the user's files, shell, other MCP servers or accounts, and against unapproved changes to the game. Does not defend against a replaced or hostile `claude`, `codex` or `agy` program, or what each company does with the conversation.

## Non-goals
- Installing, updating or signing in to an agent program.
- Letting the chat's agent use tools outside Cartridge.
- Removing API keys or local models.

## Revisit if
A program update breaks the limits twice in a quarter, or a company's terms rule this use out.

## Adoption
Owned by `src-tauri/src/agent/cli/`. Pending. Before a public release, the owner confirms the terms listed in the [design](../superpowers/specs/2026-12-28-cli-agents-in-chat-design.md#before-a-public-release).

## Validation
- **Planned:** Tests with a scripted stand-in program on every platform, plus an opt-in test that asks each real program to break its limits.
- **Executed (2026-12-28, by hand, one Mac):** Claude Code 2.1.333 and Codex 0.179.0 each held a two-message chat using a Cartridge tool. Both could be stopped mid-reply and carry on. With its optional features and the user's other MCP servers off, Codex could not write, search or run anything we asked. It did not read a file for us either, but a later check found that its edit tool still told right guesses about a file from wrong ones. Starting the chat with no environment stopped that. With only its built-in tools off, it read a file outside its folder through one of those servers. `agy` 1.5.21 blocked files, commands and other servers in print mode, but not web search.

## Links
- [Build plan](../superpowers/plans/2026-12-28-cli-agents-in-chat.md)
- [Design](../superpowers/specs/2026-12-28-cli-agents-in-chat-design.md)
- [ADR-0001](ADR-0001-tauri-pure-rust-in-process.md), [ADR-0007](ADR-0007-in-app-agent-chat-and-onboarding.md), [ADR-0014](ADR-0014-connect-agents-by-editing-their-settings.md)
