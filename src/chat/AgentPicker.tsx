import {
  Button,
  CodeBlock,
  Disclosure,
  RadioGroup,
  Select,
  Status,
  type StatusTone,
} from "@kb.ui/react";
import { type ReactNode, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { AgentAccess, CliAgentAccess, McpAccess } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { AgentStatus, CliAgent, CliKind, CliModel } from "../ipc/types";
import { ByHand, TerminalAgents } from "../mcp/TerminalAgents";
import { SlimAlert } from "../ui/SlimAlert";
import { AgentOnboarding } from "./AgentOnboarding";
import { BILLED, CLI_NAMES, SIGN_IN, effortFor } from "./agents";
import "./chat.css";

const CHOICES = [
  {
    kind: "claude_code",
    name: CLI_NAMES.claude_code,
    signIn: SIGN_IN.claude_code,
    install: "https://code.claude.com/docs/en/setup",
  },
  {
    kind: "codex",
    name: CLI_NAMES.codex,
    signIn: SIGN_IN.codex,
    install: "https://developers.openai.com/codex/cli",
  },
] as const;

type Choice = (typeof CHOICES)[number];
type Look = CliAgent | { readonly failed: string };

/** What one row holds. No look yet means the first check is still out. */
interface Row {
  readonly look: Look | null;
  readonly waiting: "check" | "pick" | null;
}

const UNASKED: Row = { look: null, waiting: null };

const WARN_BEFORE_MS = 7 * 86_400_000;
/** The Select shows a placeholder for an empty value. */
export const OWN_DEFAULT = "cartridge:default";

export interface AgentPickerProps {
  readonly agents: CliAgentAccess;
  readonly agent: AgentAccess;
  readonly status: AgentStatus | null;
  readonly onStatus: (status: AgentStatus) => void;
  /** While the API form saves or tests. */
  readonly onBusyChange?: (busy: boolean) => void;
  /** Adds the terminal rows and "Set up by hand". */
  readonly mcp?: McpAccess;
  /** There is a chat that a switch would end. */
  readonly losesChat?: boolean;
}

/** The one screen of Agent settings: the chat's agent first, the other ways folded below. */
export function AgentPicker(props: AgentPickerProps) {
  const { agents, agent, status, onStatus, onBusyChange, mcp, losesChat } = props;
  const [rows, setRows] = useState<Partial<Record<CliKind, Row>>>({});
  const [error, setError] = useState<string | null>(null);
  // Requests are numbered per agent, so a late answer can't replace a newer one.
  const latest = useRef<Partial<Record<CliKind, number>>>({});

  /** A null answer keeps what the row already shows. */
  const ask = useCallback(
    async (
      kind: CliKind,
      waiting: Row["waiting"],
      answer: () => Promise<Look | null>,
      failed: (message: string) => Look | null,
    ) => {
      const turn = (latest.current[kind] ?? 0) + 1;
      latest.current[kind] = turn;
      const isLatest = () => latest.current[kind] === turn;
      setRows((prev) => ({ ...prev, [kind]: { look: prev[kind]?.look ?? null, waiting } }));
      const look = await answer().catch((err) =>
        isLatest() ? failed(parseErrorPayload(err).message) : null,
      );
      if (!isLatest()) return;
      setRows((prev) => ({
        ...prev,
        [kind]: { look: look ?? prev[kind]?.look ?? null, waiting: null },
      }));
    },
    [],
  );
  // Each agent is asked on its own, so a slow one hides nothing.
  const check = useCallback(
    (kind: CliKind) =>
      ask(
        kind,
        "check",
        () => agents.check(kind),
        (failed) => ({ failed }),
      ),
    [agents, ask],
  );
  useEffect(() => {
    for (const { kind } of CHOICES) void check(kind);
  }, [check]);

  const choose = async (kind: CliKind, model: string | null) => {
    setError(null);
    try {
      const look = rows[kind]?.look;
      const models = look && "models" in look ? look.models : [];
      onStatus(await agents.choose(kind, model, effortFor(status, kind, models, model)));
    } catch (err) {
      setError(parseErrorPayload(err).message);
    }
  };
  const locate = (kind: CliKind) => {
    setError(null);
    return ask(
      kind,
      "pick",
      () => agents.pickProgram(kind),
      (message) => {
        setError(message);
        return null;
      },
    );
  };

  const helperMissing = Object.values(rows).some(
    ({ look }) => look && "state" in look && look.state.status === "helper_missing",
  );
  const apiInUse = Boolean(status?.provider);

  return (
    <div className="crt-cli-picker">
      <RadioGroup
        label="Chat in Cartridge with"
        description={`Uses what your agent is already set up with.${
          losesChat ? " Switching starts a new chat." : ""
        }`}
        classNames={{
          label: "crt-cli-title",
          description: "crt-cli-about",
          options: "crt-cli-rows",
        }}
        value={status?.cli ?? null}
        onValueChange={(value) => {
          const picked = CHOICES.find(({ kind }) => kind === value);
          if (picked) void choose(picked.kind, null);
        }}
      >
        {CHOICES.map((choice) => (
          <AgentRow
            key={choice.kind}
            choice={choice}
            row={rows[choice.kind] ?? UNASKED}
            savedModel={status?.cli === choice.kind ? status.model : null}
            onModel={(model) => void choose(choice.kind, model)}
            onCheck={() => void check(choice.kind)}
            onLocate={() => void locate(choice.kind)}
          />
        ))}
      </RadioGroup>
      {helperMissing && (
        <SlimAlert tone="warning" title="To build the helper,">
          run <code>cargo build -p mcp-stdio-shim</code> (add <code>--release</code> for a release
          app), or put it on your PATH.
        </SlimAlert>
      )}
      {error && (
        <SlimAlert tone="danger" title="That wasn't saved.">
          {error}
        </SlimAlert>
      )}
      {mcp && <TerminalAgents access={mcp} quiet={helperMissing} />}
      <Disclosure>
        <Disclosure.Trigger>
          Use an API key or a local model{apiInUse && " · In use"}
        </Disclosure.Trigger>
        <Disclosure.Panel>
          <AgentOnboarding
            agent={agent}
            initialStatus={apiInUse ? status : null}
            onConfigured={onStatus}
            onBusyChange={onBusyChange}
          />
        </Disclosure.Panel>
      </Disclosure>
      {mcp && (
        <Disclosure>
          <Disclosure.Trigger>Set up by hand</Disclosure.Trigger>
          <Disclosure.Panel>
            <ByHand access={mcp} quiet={helperMissing} />
          </Disclosure.Panel>
        </Disclosure>
      )}
    </div>
  );
}

interface AgentRowProps {
  readonly choice: Choice;
  readonly row: Row;
  readonly savedModel: string | null;
  readonly onModel: (model: string | null) => void;
  readonly onCheck: () => void;
  readonly onLocate: () => void;
}

/** One agent: its choice, its state and at most one thing to do about it. */
function AgentRow(props: AgentRowProps) {
  const { choice, row, onCheck, onLocate } = props;
  const { look, waiting } = row;
  const ready = look !== null && "state" in look && look.state.status === "ready";
  const group = useRef<HTMLFieldSetElement>(null);
  // Set by a button here, whose answer may take that button away.
  const pressed = useRef(false);
  useLayoutEffect(() => {
    if (waiting || !pressed.current) return;
    pressed.current = false;
    // The focus was on what is gone if it now rests on something around the row.
    const focused = document.activeElement;
    if (focused?.contains(group.current)) group.current?.focus();
  }, [waiting]);
  const press = (act: () => void) => () => {
    pressed.current = true;
    act();
  };
  const { words, ...tone } = stateLine(row);

  return (
    <fieldset
      ref={group}
      tabIndex={-1}
      className="crt-cli-row"
      aria-label={choice.name}
      // Only the radio's own arrow keys may move the choice.
      onKeyDown={(e) => {
        const onRadio = (e.target as Element).getAttribute("role") === "radio";
        if (e.key.startsWith("Arrow") && !onRadio) e.stopPropagation();
      }}
    >
      <RadioGroup.Item value={choice.kind} disabled={!ready} className="crt-cli-name">
        {choice.name}
      </RadioGroup.Item>
      <div className="crt-cli-offer">
        <output className="crt-cli-state">
          <Status {...tone}>{words}</Status>
        </output>
        <AgentControls {...props} onCheck={press(onCheck)} onLocate={press(onLocate)} />
      </div>
    </fieldset>
  );
}

/** The day a sign-in ends, once that is a week away or less. */
function endingDay(ends: string | null) {
  if (ends === null) return null;
  const date = new Date(ends);
  // False for an unreadable date too, which is no date.
  if (!(date.getTime() - Date.now() <= WARN_BEFORE_MS)) return null;
  return date.toLocaleDateString("en-US", { month: "short", day: "numeric" });
}

export function stateLine({ look, waiting }: Row): {
  words: string;
  tone?: StatusTone;
  icon?: string;
} {
  if (look === null || waiting === "check") return { words: "Checking…" };
  const trouble = (words: string) => ({ words, tone: "warning" as const, icon: "!" });
  if ("failed" in look) return trouble("Couldn't check");
  const { state } = look;
  switch (state.status) {
    case "signed_out":
      return trouble("Sign in again");
    case "not_found":
      return trouble("Not found on this computer");
    case "unusable":
      return trouble("Can't be used here yet");
    case "helper_missing":
      return trouble("Cartridge's helper is missing");
    case "ready": {
      const day = endingDay(state.signInEnds);
      if (day) return trouble(`Ready · sign-in ends ${day}`);
      const words = ["Ready", BILLED[state.billing]].filter(Boolean).join(" · ");
      return { words, tone: "success", icon: "✓" };
    }
  }
}

function AgentControls({ choice, row, savedModel, onModel, onCheck, onLocate }: AgentRowProps) {
  const { name, signIn, install } = choice;
  const { look, waiting } = row;
  if (look === null) return null;
  const checkAgain = (
    <Button
      variant="secondary"
      size="sm"
      loading={waiting === "check"}
      aria-label={`Check ${name} again`}
      onClick={onCheck}
    >
      Check again
    </Button>
  );
  const chooseProgram = (
    <Button
      variant="secondary"
      size="sm"
      loading={waiting === "pick"}
      aria-label={`Choose the ${name} program…`}
      onClick={onLocate}
    >
      Choose the program…
    </Button>
  );
  const signInHelp = (
    <>
      <CodeBlock
        className="crt-cli-code"
        title="Run this in a terminal"
        copyLabel={`Copy ${name} sign-in command`}
      >
        {signIn}
      </CodeBlock>
      {checkAgain}
    </>
  );
  const why = (reason: ReactNode, more?: ReactNode) => (
    <>
      <p>{reason}</p>
      {checkAgain}
      {more}
    </>
  );
  if ("failed" in look) return why(look.failed);
  const { state, models } = look;
  switch (state.status) {
    case "signed_out":
      return signInHelp;
    case "not_found":
      return (
        <>
          {chooseProgram}
          {/* The window can't open a browser page, so the address is there to copy. */}
          <CodeBlock
            className="crt-cli-code"
            language="text"
            title={`How to install ${name}`}
            copyLabel={`Copy ${name} install address`}
          >
            {install}
          </CodeBlock>
        </>
      );
    case "unusable":
      return why(state.reason, chooseProgram);
    case "helper_missing":
      return null;
    case "ready":
      return (
        <>
          <Select
            className="crt-cli-model"
            label={`${name} model`}
            classNames={{ label: "crt-sr-only" }}
            {...modelChoices(models, savedModel)}
            onValueChange={(next) => {
              if (next !== null) onModel(next === OWN_DEFAULT ? null : next);
            }}
          />
          {endingDay(state.signInEnds) && (
            <Disclosure className="crt-cli-how">
              <Disclosure.Trigger>Show me how</Disclosure.Trigger>
              <Disclosure.Panel>{signInHelp}</Disclosure.Panel>
            </Disclosure>
          )}
        </>
      );
  }
}

/** An agent's own models. With no default among them, "Default model" stands for its own. */
export function modelChoices(models: readonly CliModel[], saved: string | null) {
  const own = models.find((model) => model.isDefault);
  const options = models.map(({ id, name }) => ({ value: id, label: name }));
  if (!own) options.unshift({ value: OWN_DEFAULT, label: "Default model" });
  const value = saved ?? own?.id ?? OWN_DEFAULT;
  // A saved model that is no longer listed still shows under its own id.
  if (!options.some((option) => option.value === value)) options.push({ value, label: value });
  return { value, options };
}
