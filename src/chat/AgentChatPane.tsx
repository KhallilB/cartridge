import { Badge, Button, Callout, Input, Textarea } from "@kb.ui/react";
import { type FormEvent, type KeyboardEvent, useEffect, useMemo, useRef, useState } from "react";
import type { StudioClient } from "../ipc/client";
import { parseCheckpointListResponse, parseErrorPayload } from "../ipc/contracts";
import type {
  AgentStatus,
  CheckpointRecord,
  EntitySchema,
  ProposalSummary,
  StudioEvent,
} from "../ipc/types";
import type { SchemeId } from "../ui/schemes";
import { AgentOnboarding } from "./AgentOnboarding";
import { ChatProposalCard } from "./ChatProposalCard";
import { type ChatItem, TURN_CANCELLED, buildChatTimeline } from "./model";
import "./chat.css";

const EMPTY_SCHEMAS: readonly EntitySchema[] = [];
const TOOL_TONE = {
  error: "danger",
  completed: "success",
  started: "info",
  stopped: "neutral",
} as const;
const revOf = (res: unknown, fb: number) =>
  typeof res === "object" && res !== null && "rev" in res && typeof res.rev === "number"
    ? res.rev
    : fb;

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
  readonly onBeforeRewind?: (run: () => void) => void;
  readonly onNotify?: (n: {
    title: string;
    description: string;
    type: "success" | "error" | "info";
  }) => void;
}

/** Interactive agent chat docked inside <main> so the right-column emulator stays visible. */
export function AgentChatPane(props: AgentChatPaneProps) {
  const { client, projectId, headRev, loadedRev = null, activity, proposals, scheme } = props;
  const { schemas = EMPTY_SCHEMAS, onCommitted, onBeforeRewind, onNotify } = props;
  const [prompt, setPrompt] = useState("");
  const promptRef = useRef<HTMLTextAreaElement>(null);
  const [streaming, setStreaming] = useState(false);
  const [setupOpen, setSetupOpen] = useState(false);
  const [status, setStatus] = useState<AgentStatus | null>(null);
  const [pinRev, setPinRev] = useState<number | null>(null);
  const [pinLabel, setPinLabel] = useState("");
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [savedPins, setSavedPins] = useState<readonly CheckpointRecord[]>([]);
  const agent = client.agent;
  // Closing the project takes the Stop button away, so stop its turn and forget the chat too.
  useEffect(() => {
    if (!agent) return;
    return () => void agent.newChat(projectId).catch(() => {});
  }, [agent, projectId]);
  useEffect(() => {
    let active = true;
    void client
      .invokeCommand("checkpoint_list", { project_id: projectId, offset: 0, limit: 50 })
      .then((raw) => {
        const res = parseCheckpointListResponse(raw);
        if (active && res.ok) setSavedPins(res.value.items);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [client, projectId]);
  const items = useMemo(() => {
    const live = buildChatTimeline(activity, proposals);
    const seenPins = new Set(
      live.flatMap((i) => (i.kind === "checkpoint" ? [i.checkpoint.id] : [])),
    );
    const seenProps = new Set(live.flatMap((i) => (i.kind === "proposal" ? [i.proposalId] : [])));
    const pins: ChatItem[] = savedPins
      .filter((c) => !seenPins.has(c.id))
      .map((checkpoint) => ({ kind: "checkpoint", id: `chk-${checkpoint.id}`, checkpoint }));
    const pending: ChatItem[] = proposals
      .filter((p) => p.status === "pending" && !seenProps.has(p.id))
      .map((proposal) => ({
        kind: "proposal",
        id: `prop-${proposal.id}`,
        proposalId: proposal.id,
        proposal,
      }));
    return [...pins, ...pending, ...live];
  }, [activity, proposals, savedPins]);
  const behind = loadedRev !== null && headRev > loadedRev;

  const cancel = () => agent && streaming && void agent.cancelTurn();
  const notify = (title: string, description: string) =>
    onNotify?.({ title, description, type: "success" });
  const run = async (key: string, fn: () => Promise<void>) => {
    setError(null);
    setBusyKey(key);
    try {
      await fn();
    } catch (e) {
      setError(parseErrorPayload(e).message);
    } finally {
      setBusyKey(null);
    }
  };
  const send = async (e: FormEvent) => {
    e.preventDefault();
    const text = prompt.trim();
    if (!agent || !text || streaming) return;
    setError(null);
    setPrompt("");
    setStreaming(true);
    // Send is disabled while streaming, which would drop focus and leave Esc unheard.
    promptRef.current?.focus();
    try {
      await agent.sendMessage({ project_id: projectId, prompt: text });
    } catch (err) {
      setPrompt((cur) => (cur.trim() === "" ? text : cur));
      const { code, message } = parseErrorPayload(err);
      if (code !== TURN_CANCELLED) setError(message);
    } finally {
      setStreaming(false);
    }
  };
  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    if (e.key === "Escape" && streaming) {
      e.preventDefault();
      cancel();
    }
  };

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

  const renderItem = (item: ChatItem) => {
    if (item.kind === "prompt")
      return (
        <div key={item.id} className="crt-chat-prompt">
          <span className="wb-palette-meta crt-voice-names">You</span>
          <p className="crt-voice-reads">{item.text}</p>
        </div>
      );
    if (item.kind === "stopped")
      return (
        <p key={item.id} className="crt-chat-stopped wb-palette-meta crt-voice-reads">
          Stopped
        </p>
      );
    if (item.kind === "assistant")
      return (
        <p key={item.id} className="crt-chat-prose crt-voice-reads">
          {item.text || (item.done ? "" : "…")}
        </p>
      );
    if (item.kind === "tool")
      return (
        <div key={item.id} className="crt-chat-row">
          <Badge tone={TOOL_TONE[item.status]} appearance="chip" mono preserveCase>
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
          onBeforeApprove={onBeforeRewind}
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
            {behind && item.rev === headRev && (
              <Button
                type="button"
                variant="primary"
                size="sm"
                loading={busyKey === "reload"}
                onClick={() =>
                  void run("reload", async () => {
                    await client.invokeCommand("emu_reload_latest", { project_id: projectId });
                    notify("Reloaded", `Emulator seated at r${headRev}.`);
                  })
                }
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
                onClick={() =>
                  void run(`pin-${item.rev}`, async () => {
                    const label = pinLabel.trim() || `r${item.rev} checkpoint`;
                    await client.invokeCommand("checkpoint_pin", {
                      project_id: projectId,
                      rev: item.rev,
                      label,
                    });
                    setPinRev(null);
                    setPinLabel("");
                    notify("Checkpoint pinned", `${label} (r${item.rev})`);
                  })
                }
              >
                Save pin
              </Button>
            </div>
          )}
        </div>
      );
    const { id: cid, rev, label } = item.checkpoint;
    return (
      <div key={item.id} className="crt-chat-milestone">
        <div className="crt-chat-row">
          <Badge tone="info" appearance="chip" mono preserveCase>
            {label}
          </Badge>
          <span className="wb-palette-meta crt-voice-counts">r{rev}</span>
          <Button
            type="button"
            variant="secondary"
            size="sm"
            aria-label={`Rewind to r${rev}`}
            loading={busyKey === `rewind-${cid}`}
            onClick={() => {
              const go = () =>
                void run(`rewind-${cid}`, async () => {
                  const nextRev = revOf(
                    await client.invokeCommand("checkpoint_rewind", {
                      project_id: projectId,
                      checkpoint_id: cid,
                    }),
                    headRev + 1,
                  );
                  await onCommitted?.(nextRev);
                  notify("Rewound", `Back to r${rev}, saved as r${nextRev}.`);
                });
              if (onBeforeRewind) onBeforeRewind(go);
              else go();
            }}
          >
            Rewind
          </Button>
        </div>
      </div>
    );
  };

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
            disabled={streaming}
            onClick={() =>
              void run("new-chat", async () => {
                await agent.newChat(projectId);
                promptRef.current?.focus();
              })
            }
          >
            New chat
          </Button>
        )}
        {agent && (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={() =>
              void run("config", async () => {
                try {
                  setStatus(await agent.status());
                } finally {
                  // Setup is where unreadable settings get repaired, so open it either way.
                  setSetupOpen(true);
                }
              })
            }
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
        {items.map(renderItem)}
      </div>
      <form className="crt-chat-composer" onSubmit={(e) => void send(e)}>
        <Textarea
          ref={promptRef}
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
            <Button type="button" variant="secondary" size="sm" onClick={cancel}>
              Stop (Esc)
            </Button>
          )}
        </div>
      </form>
    </section>
  );
}
