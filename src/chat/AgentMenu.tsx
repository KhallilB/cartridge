import { Button, Menu } from "@kb.ui/react";
import { useCallback, useEffect, useId, useRef, useState } from "react";
import type { CliAgentAccess } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { AgentStatus, CliAgent, CliKind } from "../ipc/types";
import { OWN_DEFAULT, modelChoices } from "./AgentPicker";
import { BILLED, CLI_KINDS, CLI_NAMES, agentLabel, effortFor } from "./agents";

type Looks = Partial<Record<CliKind, CliAgent>>;

/** A row for each model of each ready agent. */
function choicesFrom(looks: Looks, status: AgentStatus | null) {
  const used = status?.cli ?? null;
  return CLI_KINDS.flatMap((kind) => {
    const found = looks[kind];
    if (found?.state.status !== "ready") return [];
    const billed = BILLED[found.state.billing];
    const { options, value } = modelChoices(
      found.models,
      kind === used ? (status?.model ?? null) : null,
    );
    return options.map((model) => {
      const isListed = found.models.some(({ id }) => id === model.value);
      const gone = !isListed && model.value !== OWN_DEFAULT && "no longer listed";
      const words = [CLI_NAMES[kind], model.label, billed, gone].filter(Boolean).join(" · ");
      return { kind, model, words, checked: kind === used && model.value === value };
    });
  });
}

export interface AgentMenuProps {
  readonly agents: CliAgentAccess;
  readonly status: AgentStatus | null;
  readonly onStatus: (status: AgentStatus) => void;
  readonly onSettings: () => void;
  readonly onError: (message: string) => void;
  /** There is a chat that a switch would end. */
  readonly losesChat?: boolean;
  /** A reply is coming, which a switch would cut off. */
  readonly busy?: boolean;
}

/** The agent and model beside the message box, and a short way to change them. */
export function AgentMenu(props: AgentMenuProps) {
  const { agents, status, onStatus, onSettings, onError, losesChat, busy } = props;
  const [looks, setLooks] = useState<Looks>({});
  // Held while the menu is open, so no row moves under the pointer.
  const [listed, setListed] = useState<Looks | null>(null);
  const note = useId();
  const said = busy
    ? "You can switch once the reply ends."
    : losesChat && "Switching starts a new chat.";
  const look = useCallback(
    async (kind: CliKind) => {
      const found = await agents.check(kind).catch(() => undefined);
      setLooks((prev) => ({ ...prev, [kind]: found }));
      return [kind, found] as const;
    },
    [agents],
  );
  const used = status?.cli ?? null;
  // The agent's list gives the model in use its name.
  useEffect(() => {
    if (used) look(used);
  }, [used, look]);

  const current = choicesFrom(looks, status).find(({ checked }) => checked);
  const shown =
    current && current.model.value !== OWN_DEFAULT
      ? `${CLI_NAMES[current.kind]} · ${current.model.label}`
      : agentLabel(status);

  const opening = useRef(0);
  const list = () => {
    const turn = ++opening.current;
    // The last list is shown again only if it offered the agent in use.
    const isKept =
      used !== null &&
      looks[used]?.state.status === "ready" &&
      CLI_KINDS.every((kind) => kind in looks);
    setListed(isKept ? looks : null);
    void Promise.all(CLI_KINDS.map(look)).then((found) => {
      if (turn === opening.current) setListed((prev) => prev ?? Object.fromEntries(found));
    });
  };

  const choose = async (kind: CliKind, value: string) => {
    const model = value === OWN_DEFAULT ? null : value;
    const effort = effortFor(status, kind, listed?.[kind]?.models ?? [], model);
    try {
      onStatus(await agents.choose(kind, model, effort));
    } catch (err) {
      onError(parseErrorPayload(err).message);
    }
  };

  return (
    <Menu onOpenChange={(open) => open && list()}>
      <Menu.Trigger
        render={
          <Button
            type="button"
            variant="ghost"
            size="sm"
            aria-label={shown ? `Change agent or model: ${shown}` : undefined}
          />
        }
      >
        <span className="crt-voice-counts">{shown ?? "Set up an agent"}</span>
      </Menu.Trigger>
      <Menu.Content
        side="top"
        align="start"
        className="crt-agent-menu crt-voice-reads"
        data-theme="dark"
        aria-describedby={said ? note : undefined}
      >
        {said && (
          <p id={note} className="crt-agent-menu-note">
            {said}
          </p>
        )}
        {!listed && <Menu.Item disabled>Checking your agents…</Menu.Item>}
        {choicesFrom(listed ?? {}, status).map(({ kind, model, words, checked }) => (
          <Menu.Item
            key={`${kind} ${model.value}`}
            role="menuitemradio"
            aria-checked={checked}
            disabled={busy}
            onClick={() => !checked && void choose(kind, model.value)}
          >
            {words}
          </Menu.Item>
        ))}
        <Menu.Separator />
        <Menu.Item onClick={onSettings}>Agent settings…</Menu.Item>
      </Menu.Content>
    </Menu>
  );
}
