import { Button, Menu } from "@kb.ui/react";
import { useCallback, useEffect, useId, useState } from "react";
import type { CliAgentAccess } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { AgentStatus, CliAgent, CliKind } from "../ipc/types";
import { OWN_DEFAULT, modelChoices } from "./AgentPicker";
import { CLI_KINDS, CLI_NAMES, agentLabel } from "./agents";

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
  const [looks, setLooks] = useState<Partial<Record<CliKind, CliAgent>>>({});
  const note = useId();
  const look = useCallback(
    (kind: CliKind) =>
      void agents.check(kind).then(
        (found) => setLooks((prev) => ({ ...prev, [kind]: found })),
        () => setLooks((prev) => ({ ...prev, [kind]: undefined })),
      ),
    [agents],
  );
  const used = status?.cli ?? null;
  // The agent's list gives the model in use its name.
  useEffect(() => {
    if (used) look(used);
  }, [used, look]);

  const choices = CLI_KINDS.flatMap((kind) => {
    const found = looks[kind];
    if (found?.state.status !== "ready") return [];
    const billed = found.state.billing === "api_key" && "uses an API key";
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
  const current = choices.find(({ checked }) => checked);
  const shown =
    current && current.model.value !== OWN_DEFAULT
      ? `${CLI_NAMES[current.kind]} · ${current.model.label}`
      : agentLabel(status);

  const choose = async (kind: CliKind, model: string) => {
    try {
      onStatus(await agents.choose(kind, model === OWN_DEFAULT ? null : model));
    } catch (err) {
      onError(parseErrorPayload(err).message);
    }
  };

  return (
    <Menu onOpenChange={(open) => open && CLI_KINDS.forEach(look)}>
      <Menu.Trigger
        render={
          <Button
            type="button"
            variant="ghost"
            size="sm"
            aria-label={`Change agent or model: ${shown ?? "not set up"}`}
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
        aria-describedby={losesChat ? note : undefined}
      >
        {losesChat && (
          <p id={note} className="crt-agent-menu-note">
            Switching starts a new chat.
          </p>
        )}
        {CLI_KINDS.some((kind) => !(kind in looks)) && (
          <Menu.Item disabled>Checking your agents…</Menu.Item>
        )}
        {choices.map(({ kind, model, words, checked }) => (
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
