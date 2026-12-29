import { Button, CopyableText, Disclosure, RadioGroup, Select, Status } from "@kb.ui/react";
import { useCallback, useEffect, useState } from "react";
import type { AgentAccess, CliAgentAccess, McpAccess } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { AgentStatus, CliAgent, CliKind, CliModel } from "../ipc/types";
import { ByHand, TerminalAgents } from "../mcp/TerminalAgents";
import { SlimAlert } from "../ui/SlimAlert";
import { AgentOnboarding } from "./AgentOnboarding";
import "./chat.css";

const CHOICES = [
  {
    kind: "claude_code",
    name: "Claude Code",
    signIn: "claude auth login",
    install: "https://code.claude.com/docs/en/setup",
  },
  {
    kind: "codex",
    name: "Codex",
    signIn: "codex login",
    install: "https://developers.openai.com/codex/cli",
  },
] as const;

type Choice = (typeof CHOICES)[number];
/** Null while the agent is being checked. */
type Look = CliAgent | { readonly failed: string } | null;

const WARN_BEFORE_MS = 7 * 86_400_000;
/** The Select shows a placeholder for an empty value. */
const OWN_DEFAULT = "cartridge:default";

export interface AgentPickerProps {
  readonly agents: CliAgentAccess;
  readonly agent: AgentAccess;
  readonly status: AgentStatus | null;
  readonly onStatus: (status: AgentStatus) => void;
  /** While the API form saves or tests. */
  readonly onBusyChange?: (busy: boolean) => void;
  /** Adds the terminal rows and "Set up by hand". */
  readonly mcp?: McpAccess;
}

/** The one screen of Agent settings: the chat's agent first, the other ways folded below. */
export function AgentPicker(props: AgentPickerProps) {
  const { agents, agent, status, onStatus, onBusyChange, mcp } = props;
  const [looks, setLooks] = useState<Partial<Record<CliKind, Look>>>({});
  const [error, setError] = useState<string | null>(null);

  // Each agent is asked on its own, so a slow one hides nothing.
  const check = useCallback(
    async (kind: CliKind) => {
      setLooks((prev) => ({ ...prev, [kind]: null }));
      let look: Look;
      try {
        const [found] = await agents.list(kind);
        look = found ?? { failed: "Cartridge got no answer about this agent." };
      } catch (err) {
        look = { failed: parseErrorPayload(err).message };
      }
      setLooks((prev) => ({ ...prev, [kind]: look }));
    },
    [agents],
  );
  useEffect(() => {
    for (const { kind } of CHOICES) void check(kind);
  }, [check]);

  const attempt = async (action: () => Promise<void>) => {
    setError(null);
    try {
      await action();
    } catch (err) {
      setError(parseErrorPayload(err).message);
    }
  };
  const choose = (kind: CliKind, model: string | null) =>
    attempt(async () => onStatus(await agents.choose(kind, model)));
  const locate = (kind: CliKind) =>
    attempt(async () => {
      const found = await agents.pickProgram(kind);
      if (found) setLooks((prev) => ({ ...prev, [kind]: found }));
    });

  const helperMissing = Object.values(looks).some(
    (look) => look && "state" in look && look.state.status === "helper_missing",
  );
  const apiInUse = Boolean(status?.provider);

  return (
    <div className="crt-cli-picker">
      <RadioGroup
        label="Chat in Cartridge with"
        description="Uses what your agent is already set up with."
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
            look={looks[choice.kind] ?? null}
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
      {mcp && <TerminalAgents access={mcp} />}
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
            <ByHand access={mcp} />
          </Disclosure.Panel>
        </Disclosure>
      )}
    </div>
  );
}

interface AgentRowProps {
  readonly choice: Choice;
  readonly look: Look;
  readonly savedModel: string | null;
  readonly onModel: (model: string | null) => void;
  readonly onCheck: () => void;
  readonly onLocate: () => void;
}

/** One agent: its choice, its state and at most one thing to do about it. */
function AgentRow(props: AgentRowProps) {
  const { choice, look } = props;
  const ready = look !== null && "state" in look && look.state.status === "ready";
  return (
    <fieldset className="crt-cli-row" aria-label={choice.name}>
      <RadioGroup.Item value={choice.kind} disabled={!ready} className="crt-cli-name">
        {choice.name}
      </RadioGroup.Item>
      {/* Arrow keys in these controls must not move the choice. */}
      <div
        className="crt-cli-offer"
        onKeyDown={(e) => e.key.startsWith("Arrow") && e.stopPropagation()}
      >
        <AgentOffer {...props} />
      </div>
    </fieldset>
  );
}

function AgentOffer({ choice, look, savedModel, onModel, onCheck, onLocate }: AgentRowProps) {
  const { name, signIn, install } = choice;
  if (look === null) return <Status>Checking…</Status>;
  const checkAgain = (
    <Button variant="secondary" size="sm" aria-label={`Check ${name} again`} onClick={onCheck}>
      Check again
    </Button>
  );
  const signInHelp = (
    <>
      <CopyableText
        label="Run this in a terminal"
        value={signIn}
        format="text"
        linkify={false}
        copyLabel={`Copy ${name} sign-in command`}
      />
      {checkAgain}
    </>
  );
  if ("failed" in look) {
    return (
      <>
        <Trouble words="Couldn't check" />
        <p>{look.failed}</p>
        {checkAgain}
      </>
    );
  }
  const { state, models } = look;
  switch (state.status) {
    case "signed_out":
      return (
        <>
          <Trouble words="Sign in again" />
          {signInHelp}
        </>
      );
    case "not_found":
      return (
        <>
          <Trouble words="Not found on this computer" />
          <Button
            variant="secondary"
            size="sm"
            aria-label={`Choose the ${name} program…`}
            onClick={onLocate}
          >
            Choose the program…
          </Button>
          {/* The window can't open a browser page, so the address is there to copy. */}
          <CopyableText
            label={`How to install ${name}`}
            value={install}
            format="text"
            linkify={false}
            copyLabel={`Copy ${name} install address`}
          />
        </>
      );
    case "unusable":
      return (
        <>
          <Trouble words="Can't be used here yet" />
          <p>{state.reason}</p>
        </>
      );
    case "helper_missing":
      return <Trouble words="Cartridge's helper is missing" />;
    case "ready": {
      const ends = state.signInEnds === null ? null : new Date(state.signInEnds);
      const soon = ends !== null && ends.getTime() - Date.now() <= WARN_BEFORE_MS;
      const day = ends?.toLocaleDateString("en-US", { month: "short", day: "numeric" });
      const note = soon
        ? ` · sign-in ends ${day}`
        : state.billing === "api_key"
          ? " · uses an API key"
          : "";
      return (
        <>
          <Status tone={soon ? "warning" : "success"} icon={soon ? "!" : "✓"}>
            Ready{note}
          </Status>
          <Select
            label={`${name} model`}
            classNames={{ label: "crt-sr-only" }}
            {...modelChoices(models, savedModel)}
            onValueChange={(next) => {
              if (next !== null) onModel(next === OWN_DEFAULT ? null : next);
            }}
          />
          {soon && (
            <Disclosure>
              <Disclosure.Trigger>Show me how</Disclosure.Trigger>
              <Disclosure.Panel>{signInHelp}</Disclosure.Panel>
            </Disclosure>
          )}
        </>
      );
    }
  }
}

/** An agent's own models. With no default among them, "Default model" stands for its own. */
function modelChoices(models: readonly CliModel[], saved: string | null) {
  const own = models.find((model) => model.isDefault);
  const options = models.map(({ id, name }) => ({ value: id, label: name }));
  if (!own) options.unshift({ value: OWN_DEFAULT, label: "Default model" });
  const value = saved ?? own?.id ?? OWN_DEFAULT;
  // A saved model that is no longer listed still shows under its own id.
  if (!options.some((option) => option.value === value)) options.push({ value, label: value });
  return { value, options };
}

const Trouble = ({ words }: { words: string }) => (
  <Status tone="warning" icon="!">
    {words}
  </Status>
);
