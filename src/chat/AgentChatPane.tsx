import { Badge, Button, Callout, Input, Textarea } from "@kb.ui/react";
import { type FormEvent, type KeyboardEvent, useEffect, useMemo, useState } from "react";
import { ProposalReviewBar } from "../approvals/ProposalReviewBar";
import { parseProposalPayload } from "../approvals/model";
import { type EntityRecord, parseEntityGetResponse } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { AgentStatus, EntitySchema, ProposalSummary, StudioEvent } from "../ipc/types";
import type { SchemeId } from "../ui/schemes";
import { AgentOnboarding } from "./AgentOnboarding";
import { buildChatTimeline } from "./model";
import "./chat.css";

const EMPTY_SCHEMAS: readonly EntitySchema[] = [];

interface CardProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  readonly proposal: ProposalSummary;
  readonly proposals: readonly ProposalSummary[];
  readonly schemas: readonly EntitySchema[];
  readonly scheme?: SchemeId;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
}

function ChatProposalCard(p: CardProps) {
  const { client, projectId, headRev, proposal, proposals, schemas, scheme, onCommitted } = p;
  const parsed = useMemo(() => parseProposalPayload(proposal.patch_json), [proposal.patch_json]);
  const ep = parsed.ok && parsed.value.kind === "entity_fields" ? parsed.value : null;
  const schema = ep ? schemas.find((s) => s.id === ep.schemaId) : undefined;
  const [record, setRecord] = useState<EntityRecord | undefined>(undefined);
  useEffect(() => {
    if (!ep) return;
    let active = true;
    void client
      .invokeCommand("entity_get", {
        project_id: projectId,
        schema_id: ep.schemaId,
        entity_id: ep.entityId,
        rev: proposal.expected_revision,
      })
      .then((raw) => {
        if (!active) return;
        const res = parseEntityGetResponse(raw);
        if (res.ok) setRecord(res.value.record);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [client, ep, projectId, proposal.expected_revision]);
  return (
    <ProposalReviewBar
      proposalId={proposal.id}
      projectId={projectId}
      headRev={headRev}
      proposals={proposals}
      schema={schema}
      record={record}
      client={client}
      scheme={scheme}
      onCommitted={onCommitted}
      onRejected={() => onCommitted?.(headRev)}
    />
  );
}

export interface AgentChatPaneProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  readonly loadedRev?: number | null;
  readonly schemas?: readonly EntitySchema[];
  readonly activity: readonly StudioEvent[];
  readonly proposals: readonly ProposalSummary[];
  readonly scheme?: SchemeId;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
  readonly onNotify?: (notice: {
    readonly title: string;
    readonly description: string;
    readonly type: "success" | "error" | "info";
  }) => void;
}

/** Interactive agent chat docked inside <main> so the right-column emulator stays visible. */
export function AgentChatPane(props: AgentChatPaneProps) {
  const { client, projectId, headRev, loadedRev = null, activity, proposals, scheme } = props;
  const { schemas = EMPTY_SCHEMAS, onCommitted, onNotify } = props;
  const [prompt, setPrompt] = useState("");
  const [streaming, setStreaming] = useState(false);
  const [setupOpen, setSetupOpen] = useState(false);
  const [status, setStatus] = useState<AgentStatus | null>(null);
  const [pinRev, setPinRev] = useState<number | null>(null);
  const [pinLabel, setPinLabel] = useState("");
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const items = useMemo(() => buildChatTimeline(activity, proposals), [activity, proposals]);
  const agent = client.agent;
  const emulatorBehind = loadedRev !== null && headRev > loadedRev;

  const cancelTurn = () => {
    if (agent && streaming) void agent.cancelTurn();
  };
  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    if (e.key === "Escape" && streaming) {
      e.preventDefault();
      cancelTurn();
    }
  };
  const runAction = async (key: string, fn: () => Promise<void>) => {
    setError(null);
    setBusyKey(key);
    try {
      await fn();
    } catch (err) {
      setError(parseErrorPayload(err).message);
    } finally {
      setBusyKey(null);
    }
  };
  const sendPrompt = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = prompt.trim();
    if (!agent || !trimmed || streaming) return;
    setError(null);
    setPrompt("");
    setStreaming(true);
    try {
      await agent.sendMessage({ project_id: projectId, prompt: trimmed });
    } catch (err) {
      setError(parseErrorPayload(err).message);
    } finally {
      setStreaming(false);
    }
  };
  const runReload = () =>
    runAction("reload", async () => {
      await client.invokeCommand("emu_reload_latest", { project_id: projectId });
      onNotify?.({
        title: "Reloaded",
        description: `Emulator seated at r${headRev}.`,
        type: "success",
      });
    });
  const savePin = (rev: number) =>
    runAction(`pin-${rev}`, async () => {
      const label = pinLabel.trim() || `r${rev} checkpoint`;
      await client.invokeCommand("checkpoint_pin", { project_id: projectId, rev, label });
      setPinRev(null);
      setPinLabel("");
      onNotify?.({
        title: "Checkpoint pinned",
        description: `${label} (r${rev})`,
        type: "success",
      });
    });
  const rewindTo = (checkpointId: string, rev: number) =>
    runAction(`rewind-${checkpointId}`, async () => {
      const res = await client.invokeCommand("checkpoint_rewind", {
        project_id: projectId,
        checkpoint_id: checkpointId,
      });
      const nextRev =
        typeof res === "object" && res !== null && "rev" in res && typeof res.rev === "number"
          ? res.rev
          : headRev + 1;
      await onCommitted?.(nextRev);
      onNotify?.({
        title: "Rewound",
        description: `Back to r${rev}, saved as r${nextRev}.`,
        type: "success",
      });
    });

  if (setupOpen && agent)
    return (
      <AgentOnboarding
        agent={agent}
        initialStatus={status}
        onConfigured={(next) => {
          setStatus(next);
          setSetupOpen(false);
        }}
        onSkip={() => setSetupOpen(false)}
      />
    );

  return (
    <section className="crt-chat-pane" aria-label="Agent chat" onKeyDown={onKeyDown}>
      <div className="crt-chat-header">
        <span className="crt-voice-names">Agent Chat</span>
        {status?.model && (
          <Badge tone="neutral" appearance="chip" mono preserveCase>
            {status.model}
          </Badge>
        )}
        {agent && (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="crt-agent-actions-end"
            onClick={() => setSetupOpen(true)}
          >
            Configure agent
          </Button>
        )}
      </div>
      {error && (
        <Callout tone="danger" role="alert" title="Agent error" icon="ERR">
          {error}
        </Callout>
      )}
      <div className="crt-chat-feed" aria-live="polite">
        {items.length === 0 && (
          <p className="wb-empty crt-voice-reads">
            {agent
              ? "Ask the agent to inspect or suggest changes. Suggestions arrive as clear glass."
              : "In-app agent is available in the desktop app."}
          </p>
        )}
        {items.map((item) => {
          if (item.kind === "assistant")
            return (
              <p key={item.id} className="crt-chat-prose crt-voice-reads">
                {item.text || (item.done ? "" : "…")}
              </p>
            );
          if (item.kind === "tool")
            return (
              <div key={item.id} className="crt-chat-row">
                <Badge
                  tone={
                    item.status === "error"
                      ? "danger"
                      : item.status === "completed"
                        ? "success"
                        : "info"
                  }
                  appearance="chip"
                  mono
                  preserveCase
                >
                  {item.tool}
                </Badge>
                <span className="wb-palette-meta crt-voice-counts">{item.status}</span>
                {item.message && <span className="wb-palette-meta">{item.message}</span>}
              </div>
            );
          if (item.kind === "error")
            return (
              <Callout key={item.id} tone="danger" role="alert" title={item.code} icon="ERR">
                {item.message}
              </Callout>
            );
          if (item.kind === "proposal")
            return item.proposal?.status === "pending" ? (
              <ChatProposalCard
                key={item.id}
                client={client}
                projectId={projectId}
                headRev={headRev}
                proposal={item.proposal}
                proposals={proposals}
                schemas={schemas}
                scheme={scheme}
                onCommitted={onCommitted}
              />
            ) : (
              <div key={item.id} className="crt-chat-row">
                <span className="wb-palette-meta crt-voice-counts">
                  Proposal {item.proposalId} · {item.proposal?.status ?? "dismissed"}
                </span>
              </div>
            );
          if (item.kind === "revision")
            return (
              <div key={item.id} className="crt-chat-milestone">
                <div className="crt-chat-row">
                  <span className="crt-voice-counts">Committed r{item.rev}</span>
                  {emulatorBehind && item.rev === headRev && (
                    <Button
                      type="button"
                      variant="primary"
                      size="sm"
                      loading={busyKey === "reload"}
                      onClick={() => void runReload()}
                    >
                      Seat &amp; Reload r{headRev}
                    </Button>
                  )}
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    onClick={() => {
                      setPinRev(item.rev);
                      setPinLabel(`r${item.rev} checkpoint`);
                    }}
                  >
                    Pin checkpoint
                  </Button>
                </div>
                {pinRev === item.rev && (
                  <div className="crt-chat-row">
                    <Input
                      label="Checkpoint label"
                      size="sm"
                      value={pinLabel}
                      onChange={(e) => setPinLabel(e.target.value)}
                    />
                    <Button
                      type="button"
                      variant="secondary"
                      size="sm"
                      loading={busyKey === `pin-${item.rev}`}
                      onClick={() => void savePin(item.rev)}
                    >
                      Save pin
                    </Button>
                  </div>
                )}
              </div>
            );
          return (
            <div key={item.id} className="crt-chat-milestone">
              <div className="crt-chat-row">
                <Badge tone="info" appearance="chip" mono preserveCase>
                  {item.checkpoint.label}
                </Badge>
                <span className="wb-palette-meta crt-voice-counts">r{item.checkpoint.rev}</span>
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  aria-label={`Rewind to r${item.checkpoint.rev}`}
                  loading={busyKey === `rewind-${item.checkpoint.id}`}
                  onClick={() => void rewindTo(item.checkpoint.id, item.checkpoint.rev)}
                >
                  Rewind
                </Button>
              </div>
            </div>
          );
        })}
      </div>
      <form className="crt-chat-composer" onSubmit={(e) => void sendPrompt(e)}>
        <Textarea
          label="Message"
          rows={2}
          resize="vertical"
          value={prompt}
          onValueChange={setPrompt}
          disabled={!agent}
          placeholder="Ask the agent to inspect entities or propose edits…"
        />
        <div className="crt-agent-actions">
          <Button type="submit" variant="primary" size="sm" disabled={!agent || streaming}>
            Send
          </Button>
          {streaming && (
            <Button type="button" variant="secondary" size="sm" onClick={cancelTurn}>
              Stop (Esc)
            </Button>
          )}
        </div>
      </form>
    </section>
  );
}
