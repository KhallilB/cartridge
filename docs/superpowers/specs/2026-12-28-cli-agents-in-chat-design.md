# Your Own Agents in Cartridge's Chat

Date: 2026-12-28. Status: Approved 2026-12-28. [Build plan](../plans/2026-12-28-cli-agents-in-chat.md). Decision: [ADR-0022](../../adrs/ADR-0022-run-the-users-own-agent-programs-in-chat.md).

Lines marked **(call)** were decided by the writer, not the owner. Correct any of them.

## Intent
Cartridge's chat should work with the agents people already have. Today it asks for an API key, while Claude Code, Codex and `agy` can only drive Cartridge from their own windows. The owner asked for three things: these agents and their models inside Cartridge, as the default, with API keys still available; and smoother setup and use.

## Goals
- Someone signed in to one of these agents can open a project and send a message with no setup.
- The model list comes from the agent, so new models appear without a Cartridge update.
- Problems such as an expired sign-in show before the first message, with the fix.
- Suggestions, approvals, Stop and New chat work the same with every agent.

## Non-goals
- Installing, updating or signing in to an agent from Cartridge.
- Giving the chat's agent files, a shell, the web or other MCP servers.
- Changing the iPhone app.

## What would make this a failure
- An agent reaches something outside Cartridge.
- A change is saved without approval.
- Someone is billed in a way the screen did not show.

## What we tested
On one Mac, 2026-12-28, with throwaway files. "Not tested" items need a test before their code is written.

| | Claude Code 2.1.333 | Codex 0.179.0 | agy 1.5.21 |
|---|---|---|---|
| Models without a chat turn | `initialize` request, 0.5 s | `model/list`, 0.4 s | `agy models` |
| Sign-in without a chat turn | `claude auth status`, with end date | `codex login status` | Not tested |
| Two-message chat with a Cartridge tool | Works | Works | One message, in ACP mode only |
| Limited to Cartridge | Yes: no other tools listed | Yes, once its optional features and the user's other MCP servers are off | Not fully: web search stays on |
| Stop during a reply, then carry on | Works: `interrupt` request | Works: `turn/interrupt` | Not tested |

Findings that shape the design:
- **Codex loads the user's MCP servers.** Its built-in tools were off, yet it ran JavaScript through another server and read a file outside its folder. Turning each server off for that run fixed it.
- **Codex can list its own features.** The `code_mode_` group must stay on, or it can't reach Cartridge. With the rest off, it still offered a tool that edits files. Read-only access made each edit fail, but the error said whether a guess about a file was right. With no environment, which is an option Codex marks as experimental, that tool fails before it looks at a file. Codex keeps `unified_exec` and `daemon_updates` on even when told to turn them off, but neither offers the model a tool. Code run through it could not open files, read the environment or use the network.
- **`agy` ignores our limits in ACP mode.** It ran a shell command without asking. In print mode it obeyed them, except for web search.
- **`agy` print mode could not reach Cartridge** through the connection saved on this Mac. The likely cause is that its address and key change at each launch.
- **Codex picks the right service for a model.** A GPT model worked although this Mac's Codex default is an Ollama model. Picking an Ollama model from the list was not tested.
- **Codex was not found by the app.** It was installed with `mise`, in a folder Cartridge does not search.

## Approaches
1. **Each agent's own interface (approved by the owner).** Three small adapters behind one Rust trait. No extra programs.
2. **One shared protocol (ACP).** Less code here, but needs helper programs for Claude Code and Codex, and `agy` can't be limited in it.
3. **Restart the agent for every message.** Simplest, but slower, and the agent must save chats to disk. Used only for `agy`, which needs it.

## What people see

### First use
With no saved choice, opening the chat checks the three agents. The first one that is ready with a sign-in is selected, in the order Claude Code, Codex, `agy` **(call)**, with its own default model. One billed to an API key or another service is never selected by itself: the person picks it in Agent settings. The message box takes typing at once. While the agents are checked the chat says so and Send waits; setup is offered only once every check has ended without a pick. Nothing is sent to a model until the person sends a message.

If none can be selected, the empty chat shows the setup below. A saved API or local setup stays selected until the person switches.

### Agent settings
```
Choose your agent
 ● Claude Code   Ready                    [Opus          ▾]
 ○ Codex         Ready                    [GPT-6.3-Astra ▾]

 Use an API key or local model instead…
 Use Cartridge from your agent's own window…
```
The last line became its own part of this screen (CRT-142): "Use Cartridge from your terminal", one line for each of Claude Code, Codex and `agy` with Connect only when there is something to do, and "Set up by hand", folded, with the address and commands. No token is shown.

| State | Shown | Offered |
|---|---|---|
| Ready | Ready | Model list |
| Ready, billed to an API key | Ready · uses an API key | Model list |
| Ready, through another service | Ready · uses another service | Model list |
| Sign-in ends within 7 days **(call)** | Ready · sign-in ends Jan 27 | Show me how |
| Signed out or expired | Sign in again | The command to copy, and Check again |
| Not found | Not found on this computer | Choose the program…, and the install address to copy |
| Too old or not limitable | Can't be used here yet | One line saying why, Choose the program…, and Check again |
| Cartridge's own helper is missing | Cartridge's helper is missing | How to build it, as today |

A Codex set to a model service that needs no sign-in, such as a local one, is Ready and offers only its own default model.

### In the chat
- The button beside the message box reads like `Codex · GPT-6.3-Astra`. A chosen effort follows, as in `· High`. It opens a picker: whose models to show, a search box, that agent's models, the effort, and Agent settings. Only the models scroll. Looking at another agent's models changes nothing; picking one saves at once and the picker stays open. An agent that isn't ready says why.
- The picker offers how hard the model in use thinks, its effort. It lists only the levels the agent names for that model, and nothing for a model that names none. Until the person picks one, the agent's own default applies. A new model that doesn't list the chosen level goes back to that default, and the picker says so. The owner asked for this on 2026-12-29.
- Switching agent, model or effort starts a new chat. If there is a conversation, Cartridge says so first. **(call)**
- If the sign-in ends mid-chat, the message returns to the box with "Sign in again" beside it.
- If the agent's program ends, after an error or a Stop it didn't confirm, the chat says the next message starts a new conversation.

### API keys and local models
The current form stays. The model box still takes any typed name. The provider's list, from the address the connection test already calls, shows under it. Entering the box reads it only for the provider's own address, an address on this computer, or the saved address with nothing new in the key box. Otherwise a List models button reads it, so that a typed key is never sent to a typed address unasked. **(call)**

## How it works
```mermaid
flowchart LR
  Chat[Chat pane] --> Host[Agent host]
  Host -->|API key or local model| API[Provider over HTTPS]
  Host -->|CLI adapter| CLI[claude, codex or agy]
  CLI -->|mcp-stdio-shim, chat key| MCP[Cartridge MCP server]
  MCP --> Reg[Command registry]
  Reg --> Card[Suggestion card, waits for approval]
```

### Starting an agent
- Code lives in `src-tauri/src/agent/cli/`: one adapter per agent and one shared process module. `AgentHost` picks the API path or a CLI adapter from the saved choice.
- An adapter can report state, list models, start a chat, send a message and stream the reply, stop a reply, and end the chat.
- The process starts on the first message, in an empty private folder, without a shell. It ends on New chat, a change of agent, model or effort, closing the project, or quitting. The whole process tree ends with it.
- `CLAUDECODE` is removed from its environment, as the agent tests already do. The rest stays.
- **Billing:** the screen shows what this chat will use, read from the agent when it is started with the chat's own options (Claude Code's `initialize` reply names the sign-in in use). A key or cloud service set up only in Claude Code's settings files is not used, because those files are not loaded. **(call)**
- Finding a program: `PATH`, today's folders, then the usual `mise`, `nvm`, `fnm`, `volta`, `asdf` and `pnpm` folders, newest version first. A program the user picked wins. Its folder is added to `PATH`, because Codex may need the `node` beside it.
- On Windows only `.exe` programs are used. A `.cmd` install would need a shell, so it shows "Can't be used here yet". **(call)**
- Chats need `mcp-stdio-shim` beside the app. Nothing builds it with the app today, so the first PR that needs it makes the dev and build commands do so.
- Saved settings from today must still load. A saved choice names the agent, model and effort, and holds no secret.
- **Effort:** Cartridge knows `none`, `minimal`, `low`, `medium`, `high`, `xhigh` and `max`. Any other level is never offered, saved or sent. Codex's `ultra` is one of those, because it hands work to other agents.
- **A saved effort the model no longer lists** doesn't stop the chat. Codex then gets no effort, so its own default applies. Claude Code runs an unsupported `max` or `xhigh` as `high`, and ignores `none` and `minimal`, so its own default applies. **(call)**

### Limiting an agent
| Agent | Turned off | Checked before anything is trusted |
|---|---|---|
| Claude Code | No built-in tools, settings files, hooks, skills, plugins or browser; only our MCP server. No files attached by `@path`, and every `@` we send is kept apart from what follows. Messages from other sessions are held | Its opening report lists only our server and tools, and the server is connected. It arrives after the message is sent, so a mismatch ends the process at once. A reply to another session's message ends the chat |
| Codex | Every feature that `codex features list` reports as on, except the `code_mode_` group; web search; other agents; the user's `notify` program; every MCP server the user has; the list of their skills; read-only, with no environment to work in | Before the first message, from the running program: no environment, read-only, no approvals, the features still on, web search, other agents, `notify` and the list of skills off, and tools only from our server |
| agy | Session rules that deny files, commands and web addresses, and allow only our MCP server | See below |

Turning off everything except a short keep list means a feature added by a Codex update is off too. As a second guard, any report of a tool that isn't ours, from any agent, ends the chat.

The unseen spaces after `@` and `$` are taken out again of the chat's own tool calls, so they are never saved.

A failed check stops the chat with "Cartridge can't limit this version of Codex to its own tools." It never continues with a warning.

### The chat's own key
- The MCP server accepts a second kind of key, made for one chat, in a private file that `mcp-stdio-shim` reads.
- Calls with it count as the in-app agent (`CallerKind::EmbeddedAgent`), only for tools that read or suggest. It can read what today's in-app agent can, including the project list. It can suggest changes only in the open project. **(call)**
- The key works only while a message is being answered. Stop closes it and cancels that chat's calls, not those of agents connected from outside, so nothing can be suggested after Stop.
- The server reports those calls to the chat, so tool activity on screen comes from Cartridge and not from the agent's account of itself.
- The limit of 24 tool rounds per message becomes 24 calls. After that, tools answer that none are left. **(call)**
- The server is named `cartridge_chat`, so it can't be confused with a `cartridge` entry the user already has.

### Messages and events
The host sends the same `agent.prompt`, `agent.message`, `agent.tool_call`, `agent.error` and `agent.chat_cleared` events as today, so the chat pane needs no second path. `agent.error` also carries `chat_ended`, true when the program that held the chat is gone. The CLI holds the conversation. `Conversation` still tracks the running message, Stop and New chat.

After Stop, the agent may remember the stopped message, unlike an API chat, which forgets it. The conversation carries on. **(call)**

### How much is used
The owner approved this on 2026-12-29: live numbers only, with nothing saved and no history.

| | Claude Code | Codex |
|---|---|---|
| The plan's limits, when asked | `get_usage`, always with `skip_behaviors`. Without it, Claude Code reads the person's chats of the last seven days | `account/rateLimits/read` |
| The limits, during a chat | `rate_limit_event` | `account/rateLimits/updated` |
| How full the chat is | The token counts in the reply's stream, and the model's size from the `result` message | `thread/tokenUsage/updated` |

- Asking starts the program for a moment, the same way as the check, and sends nothing to a model.
- For each limit Cartridge keeps how long it runs, its model if it has one, how much is used and when it starts over. It takes nothing else from the answer, such as the account, plan name or credits.
- A chat billed to an API key or another service has no plan limit. If the program is old, slow, signed out or answers in another way, the numbers are not available and the chat goes on.
- The numbers travel in the answer to the message, never in an event, because a project's events can be kept on disk. They are never logged.
- Codex can also have limits that belong to one model. Those carry the model's name, or Codex's own name for the limit if it gives none, and are never shown as the whole plan's. During a chat, one that comes without a name is left out until its name is known.
- A reply brings only the limits that arrived during that message, and one that names none changes nothing. How full the chat is stays known between messages.
- With an API key or local model, the reply says how many tokens the chat holds if the provider counts them. OpenAI's own service and servers of its kind, such as Ollama, count only when asked, so Cartridge asks. If OpenAI's own service refuses the request because of that, Cartridge sends it once more without asking. Other servers may not say why they refuse, so there Cartridge tries once more after any HTTP 400 or 422.
- **Not tested:** Claude Code's real answers, because it was signed out on the Mac used. They were read from its own description of them.

What people see, approved by the owner from a drawing on 2026-12-29:

- The picker shows, between the effort and Agent settings, each limit of the plan of the agent in use and when it starts over, then how full this chat is. An API key or local model shows only the chat's tokens. A new chat, or a failure that ends the chat, clears them. No price is shown.
- The limits are read as the picker opens, after a failed or stopped message that was sent, and once as each reset time passes. Until that answers, a limit past its reset time says that it has reset. The clock is looked at every minute and when the window is shown or gets the focus, as timers stand still while the computer sleeps. A read that brings back the past reset time isn't repeated.
- A read replaces what was known, as the account or plan may have changed. A reply, and a read that a reply came during, are merged with it instead, as either can be the older one. For one limit, a later reset time then wins. For the same reset time, within a minute, the higher use wins. A report without a reset time keeps the known one, unless that has passed.
- An account with no plan limit says "No plan limits on this account."
- A late answer is ignored. A limit keeps its row when newer numbers arrive, and room for two is held so that nothing above moves. A third makes the model list shorter. **(call)**
- At 80% of any limit, a notice beside the message box names the most used one and when it starts over. It is read out once as it appears, and again once that limit is all used. It goes when the limit resets or an agent without one is chosen. A full chat gets no notice.
- The model list keeps at least three rows. In less room the whole picker scrolls, as it can at 340x620 with three limits after a message. **(call)**

### agy comes last
It ships only if all of these hold; otherwise it stays usable from its own window:
1. It reaches Cartridge in print mode with a key that changes per chat, without leaving that key in the user's settings.
2. It passes the same break-out test as the others.
3. Web search can be turned off. If it can't, the owner decides whether to ship it with that stated in setup.
4. A second message keeps the conversation, also after Stop, which has to end the program.

## Checks
- A scripted stand-in program replays recorded, made-up conversations on macOS, Windows and Linux: normal reply, tool call, Stop, crash, expired sign-in, unexpected tool, unreadable output.
- Tests that a chat key can't approve, can't suggest a change in another project, and stops working on Stop and when the chat ends.
- An ignored-by-default test runs each real program and asks it to read, write, run, search and use another server. It runs before each release, never in CI.
- Screen tests for every row of the state table, first use, switching, and an existing API setup.
- By hand in the desktop app, opened from Finder: a full suggestion and approval with each agent.

## Order of work
Each is one or more small PRs, and the app works after every one.
1. Find Codex and other version-managed installs.
2. The chat's own MCP key.
3. The process module and Claude Code.
4. Codex.
5. New setup, model menu and first use. Until this lands, CLI agents are not offered.
6. Model lists for API keys.
7. `agy`, if it passes.

The first PR also updates the "Zero sidecars" rules in `AGENTS.md`, and links ADR-0001 and ADR-0007 to it.

## Before a public release
The owner confirms these. They don't block building or using it on your own computer.
- **Anthropic:** running Claude Code inside a product needs its Commercial Terms, an unmodified program, and each person's own sign-in. Its name and logo can't be part of ours. ([source](https://code.claude.com/docs/en/legal-and-compliance))
- **OpenAI:** the pages checked don't say whether another app may start Codex under a ChatGPT sign-in. Ask, or use its separate plan-usage program. ([source](https://learn.chatgpt.com/docs/app-server))
- **Google:** the terms allow running the unmodified CLI in print mode. ([source](https://antigravity.google/terms))

## Left to the builder
Names and file layout inside `agent/cli/`, the saved-settings format, time limits, exact wording, in the plain style of today's screens, and how the stand-in program is built.
