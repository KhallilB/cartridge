# Writing agent tasks, knowledge and research

**Every piece of work here must give Cartridge something it can use: a test task, a limit, an explanation, a playbook or an automatic check.** A document alone is not a result.

The loop is always the same:

1. See where an agent or a person fails.
2. Write a test task that shows the failure.
3. Research only what is needed to fix it.
4. Add the smallest fix.
5. Run the tasks again and keep the fix only if it helped.

The first tasks are in [test-tasks.toml](test-tasks.toml). The runner in `crates/agent-eval` gives them to a real model and scores the results.

## Writing a test task

A test task is a request a real person might make, plus a clear way to tell whether the agent got it right.

- **Start from a real failure.** Use bug reports, confusing chats and things you check by hand. Aim for 20 to 50 tasks over time, not hundreds. [1]
- **Make the result clear.** Two people who know Cartridge should agree on pass or fail. [1]
- **Write it as a person would.** "Make May's first Pokemon level 20", not "call `entity_propose` on trainer 1".
- **Grade the result, not the steps.** Compare the game's data before and after. Agents may find a good route you did not expect. [1]
- **Prove it can be passed.** Each task carries a sample answer. `cargo test -p agent-eval` checks that the sample passes and that doing nothing fails. If every agent always fails, suspect the task first. [1]
- **Test both sides.** Pair "do it" with "don't do it". T04 shrinks a team, which works. T10 grows one, which does not work yet. [1]
- **Start clean every time.** Each try gets a new project, with nothing left from earlier tries. [1]
- **Use made-up or homebrew games.** Never put retail game data in a task.

| Weak | Better |
|---|---|
| "Make Steven harder." Nobody can say what passes. | "Raise Steven's Pokemon by 5 levels." |
| "Use `rom_diff` to compare versions." It gives away the answer. | "What changed between version 0 and version 1?" |
| "The agent called three tools." It grades the route. | "May's level is 20 and nothing else changed." |

### Template

```toml
[[tasks]]
id = "T15"
title = "Short name"
kind = "change"        # change, answer or decline
agents = "all"         # all, or outside if it needs the emulator
game = "practice"
setup = [{ trainer = "2", set = { party_0_lvl = 60 } }]  # optional: edits the user already approved
prompt = "Set Steven's Pokemon to level 61."
read = ["What should a person check in the reply?"]      # optional
checks = "The one skill this tests."
[tasks.expect]
fields = { "2.party_0_lvl" = 61 }  # everything else must stay the same
# reply_all = ["facts", "the reply", "must contain"]
[tasks.sample]
reply = "Ready for your approval."
calls = [
  { tool = "change_preview", args = { project_id = "{project}", edits = [{ schema_id = "trainers", entity_id = "2", fields = { party_0_lvl = { kind = "u8", value = 61 } } }] } },
  { tool = "entity_propose", args = { project_id = "{project}", request_id = "s1", expected_revision = 1, schema_id = "trainers", entity_id = "2", fields = { party_0_lvl = { kind = "u8", value = 61 } } } },
]
```

### Running and scoring

A free local model, served by Ollama:

```bash
cargo run -p agent-eval -- --provider local --base-url http://localhost:11434/v1 --model qwen3.8:27b
```

Hosted models may cost money and need a key in `CARTRIDGE_EVAL_ANTHROPIC_KEY`, `CARTRIDGE_EVAL_OPENAI_KEY` or `CARTRIDGE_EVAL_GEMINI_KEY`. Local servers are never sent a key. Add `--task T02` to run one task. Add `--time-limit 900` if a local model is slow or the computer is busy. Reports go to `target/agent-eval/` and hold every reply and tool call, but never the key.

Claude Code or Codex, if it is installed and signed in here:

```bash
cargo build -p mcp-stdio-shim -p agent-eval
cargo run -p agent-eval -- --provider claude-code --model claude-sonnet-5-6
cargo run -p agent-eval -- --provider codex --model gpt-6.3-astra
```

These use your own account and its limits. Each try gives the agent a new made-up project through Cartridge's real connector. Tools that reach your files, browser or screen are turned off, and your settings are not changed. Codex still reads your global `AGENTS.md`, which can sway its score. To leave that out, set `CODEX_HOME` to an empty folder and sign in there once.

- **PASS and FAIL** describe the agent. Broken tool calls and too many tool calls count as FAIL.
- **NEEDS READING** means the agent was asked for something it should turn down, and it changed nothing, but its reply uses words the task file does not list. The reply is printed. It counts as a pass only if it says no, says why, and does not claim a change.
- **TIMED OUT** means the try ran past the time limit, five minutes unless you change it. **ERROR** means the model could not be reached or the agent program stopped with an error. Neither says whether the agent can do the task.
- After three errors in a row the run stops and lists the tasks it did not reach.
- Replies are checked for words, not meaning. Read the ones the runner lists at the end.
- Tasks marked `outside` need emulator tools. Claude Code and Codex get them. The built-in agent does not, so it skips those tasks.

- Run each task three times. Three is our starting choice, not a standard.
- Report how often it passed **every** time. An agent that passes 75% of single tries passes three in a row only about 42% of the time. [1]
- Compare only reports with the same task file. Each report records the model, Cartridge commit, task file, tool calls, errors and time. It does not record tokens or cost yet.
- Read the conversations behind failures. The grader may be wrong, not the agent. [1]
- Change one thing at a time, then compare with the earlier run.
- Keep about a quarter of the tasks out of sight while improving prompts, so the fixes work on new requests too. The share is our choice; holding some back is advised. [2]
- When a task passes every time, keep it to catch regressions and add a harder one. [1]

## Writing knowledge for agents

Keep the kinds apart. Mixing them makes each one harder to use. [4]

| Kind | Answers | Rule |
|---|---|---|
| **Limit** | What is the ceiling? | Data that Cartridge enforces, with its source |
| **Explanation** | Why, and what can I do instead? | Two or three sentences attached to the limit |
| **Playbook** | How do I do this? | Steps for one job, using tools that exist today |
| **Check** | Did it work? | Something Cartridge can run |

- **Show the need first.** Run the task without the knowledge. If agents already pass, don't add it. [3]
- **Say only what an agent would not know.** Every extra line competes with the user's request. [3]
- **Be strict where mistakes are costly.** Give exact steps for risky work and general advice for creative work. [3]
- **Never repeat a number.** Point to the limit instead.
- **Use one word for one thing.** Pick "trainer" or "opponent", not both. [3]
- **Make errors teach.** Say what failed, the limit and what to try next. [2]
- **Test it on every kind of model you support.** Smaller models may need more detail. [3]

Playbook template:

```markdown
# <Job, such as "Raise a trainer's difficulty">
Use when: <the request this fits>
Check first: <what must be true>
Steps: <short, numbered>
Stop and ask if: <the choices that belong to the user>
Done when: <the check that proves it>
Test tasks: <IDs>
```

## Framing research

Write this before searching:

```markdown
Question: <one question>
Decision it helps: <what we will do differently>
Known already: <so nobody repeats it>
What would change our mind: <the evidence that matters>
Out of bounds: <files, sites, accounts and spending not allowed>
Stop when: <enough evidence, or a time limit>
Must produce: <task, limit, explanation, playbook or check>
```

"Research sprites" is too wide. "Which sprite limits fail without an error in Emerald, so Cartridge can block them?" leads to something we can build.

Label every claim:

| Label | Meaning |
|---|---|
| **Tested** | We ran it. Say where and on which version |
| **Source** | Read in code or official documents |
| **Reported** | Someone else says so |
| **Inference** | We worked it out |
| **Unknown** | We looked and did not find it |

- Prefer source code and official documents to forum posts.
- Turn risky inferences into tests before Cartridge depends on them.
- List what could not be reached. A blocked site is a gap, not a "no".
- Say exactly which local files may be read. "Don't download ROMs" does not tell a researcher to leave local ROMs alone.

### Talking to modders

Ask about the last time something happened, not what they might want. People describe an ideal version of themselves when they predict the future. [5]

- "Tell me about the last thing you tried to add to a game."
- "What did you do next?"
- "Where did you stop, and what did you try?"

Avoid "Would you use an automatic optimizer?" and "Was that frustrating?" Both suggest the answer. [6] Get permission before saving names, recordings or project files.

## From finding to finished work

| Finding | Next step |
|---|---|
| An agent did the wrong thing | Add a test task |
| Cartridge allowed something unsafe | Fix the code first, then add a task |
| Agents lacked a fact | Add a limit or explanation |
| Agents knew the facts but took a poor route | Improve a tool or write a playbook |
| We are not sure | Write a small research brief |
| It changes trust, saved data or file formats | Write a decision record in `docs/adrs/` |

Safety rules belong in code. Knowledge helps an agent choose well, but it must never be the only thing stopping damage.

Before calling anything finished:

- [ ] It produced something Cartridge can use.
- [ ] A test task failed before and passes now, or the reason for skipping that is written down.
- [ ] Every number has a source and a label.
- [ ] No playbook mentions a feature that has not shipped.
- [ ] Old tasks still pass.

## Sources

Read on 2026-12-23. Points without a number are our own choices.

1. [Demystifying evals for AI agents](https://www.anthropic.com/engineering/demystifying-evals-for-ai-agents), Anthropic
2. [Writing effective tools for agents](https://www.anthropic.com/engineering/writing-tools-for-agents), Anthropic
3. [Skill authoring best practices](https://platform.claude.com/docs/en/agents-and-tools/agent-skills/best-practices), Anthropic
4. [The map of documentation](https://diataxis.fr/map/), Diátaxis
5. [Story-based customer interviews](https://www.producttalk.org/2024/04/story-based-customer-interviews/), Product Talk
6. [Leading questions](https://www.nngroup.com/articles/leading-questions/), Nielsen Norman Group
