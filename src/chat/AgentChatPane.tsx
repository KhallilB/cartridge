import { Button } from "@kb.ui/react";
import {
  type KeyboardEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import type { AdjustmentStore } from "../approvals/adjustments";
import { evaluateProposal } from "../approvals/model";
import { useCheckpoints } from "../approvals/useCheckpoints";
import { restoreCheckpoint, restoreRevision, whyNotSaved } from "../approvals/versionActions";
import type { BeforeRestore, EditGuard } from "../inspector/useUnsavedEdits";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type {
  AgentStatus,
  CliAgent,
  CliKind,
  EntitySchema,
  ProposalSummary,
  StudioEvent,
} from "../ipc/types";
import { LookedAt } from "../map/LookedAt";
import { type MapLook, markKey } from "../map/look";
import type { MapStore } from "../map/mapStore";
import { litPoint } from "../map/points";
import type { ShownRecords } from "../outcome/shownRecords";
import { isComposing, isPopupOpen } from "../shell/useShortcuts";
import { SlimAlert } from "../ui/SlimAlert";
import { formatVersionLabel } from "../ui/versionLabel";
import { AgentMenu } from "./AgentMenu";
import { ChatMarkdown } from "./ChatMarkdown";
import { type ChatLinks, ChatProposalCard } from "./ChatProposalCard";
import { Composer, type ComposerProps } from "./Composer";
import { LimitNotice } from "./LimitNotice";
import { MapChip, inTime, readLatest, useMapPick } from "./MapChip";
import { Milestone } from "./Milestone";
import { PickStarters, Starters } from "./Starters";
import { ToolStrip } from "./ToolStrip";
import { SIGN_IN, type SharedChecks } from "./agents";
import { type Attachment, type Changes, attachmentKey, splitPrompt, withContext } from "./context";
import { type DraftStore, createDraftStore, joinDrafts, removePoints, tearOff } from "./draft";
import {
  type ChatItem,
  type SuggestionPlaces,
  TURN_CANCELLED,
  buildChatTimeline,
  placeSuggestions,
  withSuggestions,
} from "./model";
import { checkPoints, pointToSend } from "./points";
import type { ToolItem } from "./toolSummary";
import { useUsage } from "./useUsage";
import "./chat.css";

const EMPTY_SCHEMAS: readonly EntitySchema[] = [];
/** Older checkpoints stay in their own panel, so the chat opens on the conversation. */
const SAVED_SHOWN = 3;
const STICK_PX = 64;
const SETTLED =
  "The suggestion you changed isn't waiting any more. Your message wasn't sent. Check what goes with it, then send it again.";
const STARTERS = [
  { label: "Explore changes", text: "What can I change in this game?" },
  { label: "Show records", text: "Show me some of its records" },
  { label: "Suggest a change", text: "Suggest one small change I can review" },
];

export interface AgentChatPaneProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly projectTitle?: string;
  readonly headRev: number;
  readonly romSize?: number;
  readonly loadedRev?: number | null;
  readonly schemas?: readonly EntitySchema[];
  readonly activity: readonly StudioEvent[];
  /** Whether the agent still works on your last message. */
  readonly isAnswering?: boolean;
  readonly proposals: readonly ProposalSummary[];
  readonly agentStatus?: AgentStatus | null;
  /** The message being written, when it is held outside the chat. */
  readonly message?: DraftStore;
  /** The map you look at, if any. What is picked on it goes with your message. */
  readonly map?: MapStore;
  /** Pointing on a map of this game, if it has any. */
  readonly point?: ComposerProps["point"];
  /** What the editor on that map shows. */
  readonly onMap?: ShownRecords;
  /** Whether anything in this game can be changed. */
  readonly canEdit?: boolean;
  readonly onSetUpAgent?: () => void;
  /** With these, agent and model are changed beside the message box. */
  readonly cliAgents?: SharedChecks;
  readonly onAgentStatus?: (status: AgentStatus) => void;
  /** First use is still asking the agents. */
  readonly isChecking?: boolean;
  /** Escape has a panel to close first, so it shouldn't stop the reply yet. */
  readonly escapeCloses?: boolean;
  readonly links?: ChatLinks;
  readonly adjustments?: AdjustmentStore;
  /** Send was pressed, with these changes. Its answer hears whether the turn failed. */
  readonly onSending?: (changes: readonly Changes[]) => (failed: boolean) => void;
  /** Loads the latest version into the emulator; absent where the game can't be played. */
  readonly onLoadLatest?: () => Promise<void> | void;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
  readonly onBeforeCommit?: EditGuard["onBeforeCommit"];
  readonly onBeforeRestore?: BeforeRestore;
  readonly onUnsavedChange?: EditGuard["onUnsavedChange"];
  readonly onNotify?: (n: {
    title: string;
    description: string;
    type: "success" | "error" | "info";
  }) => void;
}

type Row =
  | { readonly kind: "tools"; readonly id: string; readonly tools: readonly ToolItem[] }
  | Exclude<ChatItem, ToolItem>;

function groupTools(items: readonly ChatItem[]): readonly Row[] {
  const rows: Row[] = [];
  for (const item of items) {
    const last = rows.at(-1);
    if (item.kind !== "tool") rows.push(item);
    else if (last?.kind === "tools")
      rows[rows.length - 1] = { ...last, tools: [...last.tools, item] };
    else rows.push({ kind: "tools", id: item.id, tools: [item] });
  }
  return rows;
}

const STARTS_OVER = "Your next message starts a new conversation.";

/** What to run, since Cartridge never signs in for you. */
function SignInFix({ kind, after = "" }: { readonly kind: CliKind; readonly after?: string }) {
  return (
    <>
      Run <code>{SIGN_IN[kind]}</code> in a terminal{after}.
    </>
  );
}

/** Keeps the newest text in view until the reader scrolls away from it. */
function useStickToEnd(changed: unknown) {
  const scroller = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const [atEnd, setAtEnd] = useState(true);
  const stick = useRef(true);
  /** What is read at the top, and how far into it. */
  const reading = useRef<{ readonly on: Element; readonly part: number } | null>(null);
  /** The size and position this set or saw last, as a new size also scrolls. */
  const known = useRef({ width: 0, height: 0, top: 0 });
  const toEnd = useCallback(() => {
    const el = scroller.current;
    if (el) el.scrollTop = el.scrollHeight;
    // The box can change size before the browser says that this scrolled.
    stick.current = true;
    setAtEnd(true);
  }, []);
  const read = useCallback(() => {
    const from = scroller.current?.getBoundingClientRect().top ?? 0;
    let on: Element | null = content.current;
    const isNext = (each: Element) => {
      const { top, bottom } = each.getBoundingClientRect();
      return bottom > from && (top <= from || on === content.current);
    };
    // As deep as it goes, as an answer that is still coming in gets longer below that.
    for (let next = on; next; next = [...next.children].find(isNext) ?? null) on = next;
    const at = on?.getBoundingClientRect();
    reading.current = on && at ? { on, part: (from - at.top) / (at.height || 1) } : null;
  }, []);
  // biome-ignore lint/correctness/useExhaustiveDependencies: new content is the trigger.
  useLayoutEffect(() => {
    if (stick.current) toEnd();
  }, [changed, toEnd]);
  useEffect(() => {
    // A card grows after its record loads, with no new item to announce it.
    const el = scroller.current;
    if (!el || !content.current || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      const { clientWidth: width, clientHeight: height } = el;
      const { on, part } = reading.current ?? {};
      const isResized = width !== known.current.width || height !== known.current.height;
      if (stick.current) toEnd();
      else if (!isResized) read();
      else if (on?.isConnected && part !== undefined) {
        // Its words take more or fewer lines now, and what you were reading stays at the top.
        const at = on.getBoundingClientRect();
        el.scrollTop += at.top + at.height * part - el.getBoundingClientRect().top;
      }
      known.current = { width, height, top: el.scrollTop };
    });
    observer.observe(content.current);
    observer.observe(el);
    return () => observer.disconnect();
  }, [toEnd, read]);
  const onScroll = () => {
    const el = scroller.current;
    if (!el) return;
    const { width, height, top } = known.current;
    const isResized = width !== el.clientWidth || height !== el.clientHeight;
    // Without an observer nothing is known, and every scroll is yours.
    if (width > 0 && (isResized || top === el.scrollTop)) return;
    read();
    known.current.top = el.scrollTop;
    stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < STICK_PX;
    setAtEnd(stick.current);
  };
  return { scroller, content, atEnd, toEnd, onScroll };
}

/** The conversation is the workspace: asking, deciding and going back all happen here. */
export function AgentChatPane(props: AgentChatPaneProps) {
  const { client, projectId, headRev, loadedRev = null, activity, proposals } = props;
  const { isAnswering = false } = props;
  const {
    schemas = EMPTY_SCHEMAS,
    onLoadLatest,
    onCommitted,
    onNotify,
    agentStatus = null,
    isChecking = false,
  } = props;
  const { onBeforeCommit = (run: () => void) => run() } = props;
  const { onBeforeRestore = (run: () => void) => run() } = props;
  const agent = client.agent;
  const used = agentStatus?.cli ?? null;
  const usage = useUsage(props.cliAgents, used, activity);
  const [own] = useState(createDraftStore);
  const message = props.message ?? own;
  const { get: getDraft, set: setDraft, subscribe: onDraft, box: inputRef } = message;
  const draft = useSyncExternalStore(onDraft, getDraft);
  const [streaming, setStreaming] = useState(false);
  const [busy, setBusy] = useState(false);
  /** With the pick it is `about`, if any. It goes once you pick anything else. */
  const [error, setError] = useState<{
    title?: string;
    text: ReactNode;
    about: string | null;
    /** The agent this asks you to sign in to. */
    signIn?: CliKind;
  } | null>(null);
  /** Each agent's newest answer, whether the menu or Agent settings asked. */
  const [heard, setHeard] = useState<Partial<Record<CliKind, CliAgent>>>({});
  /** Checks up to this one began before the last send, failure or Dismiss. */
  const stale = useRef(0);
  const forgetHeard = () => {
    stale.current = props.cliAgents?.begun() ?? 0;
    setHeard({});
  };
  useEffect(
    () =>
      props.cliAgents?.onAnswer((found, check) => {
        if (check <= stale.current) return;
        setHeard((prev) => ({ ...prev, [found.kind]: found }));
        if (found.state.status !== "ready") return;
        setError((prev) => (prev?.signIn === found.kind ? null : prev));
      }),
    [props.cliAgents],
  );
  const [pointWarnings, setPointWarnings] = useState<readonly string[]>([]);
  // Off for the first paint, so an earlier conversation is simply there and only news moves.
  const [live, setLive] = useState(false);
  useEffect(() => setLive(true), []);
  const isSetUp = agent !== undefined && agentStatus?.configured === true;
  const points = message
    .points()
    .filter(({ isLoose }) => !isLoose)
    .map((point) => pointToSend(point, schemas));
  const source = { client, projectId, headRev, schemas };
  const map = isSetUp ? props.map : undefined;
  const picked = useMapPick(source, map);
  const changes = useRef<readonly Changes[]>([]);
  const latest = useRef({ proposals, headRev });
  useLayoutEffect(() => {
    latest.current = { proposals, headRev };
  }, [proposals, headRev]);
  const subject = useRef<string | null>(null);
  subject.current = picked?.subject ?? null;
  if (error && error.about !== null && error.about !== subject.current) setError(null);
  /** Stops the check of what is picked, while that runs. */
  const stopCheck = useRef<(() => void) | null>(null);
  // Ahead of the map, where Escape would change who goes with the message.
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (!stopCheck.current || e.key !== "Escape" || e.repeat) return;
      if (isComposing(e) || isPopupOpen()) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      stopCheck.current();
    };
    window.addEventListener("keydown", onKey, { capture: true });
    return () => window.removeEventListener("keydown", onKey, { capture: true });
  }, []);
  /** The newest message that was recorded. A long turn pushes it out of `activity` again. */
  const lastPrompt = useRef(0);
  useLayoutEffect(() => {
    for (const { kind, seq } of activity) if (kind === "agent.prompt") lastPrompt.current = seq;
  }, [activity]);
  const saved = useCheckpoints(client, projectId, activity);

  // Closing the project takes the Stop button away, so stop its turn and forget the chat too.
  useEffect(() => {
    if (!agent) return;
    return () => {
      stopCheck.current?.();
      void agent.newChat(projectId).catch(() => {});
    };
  }, [agent, projectId]);

  const timeline = useMemo(() => buildChatTimeline(activity, proposals), [activity, proposals]);
  // A card stays once it has been shown, so approving it doesn't take the result away.
  const [placed, setPlaced] = useState<SuggestionPlaces | null>(null);
  const places = placeSuggestions(placed, timeline, proposals);
  if (places !== placed) setPlaced(places);
  const items = useMemo(() => {
    const seen = new Set(timeline.map((item) => item.id));
    const attachments = saved.items
      .slice(0, SAVED_SHOWN)
      .reverse()
      .map(
        (checkpoint) => ({ kind: "checkpoint", id: `chk-${checkpoint.id}`, checkpoint }) as const,
      )
      .filter((item) => !seen.has(item.id));
    return [...attachments, ...withSuggestions(timeline, proposals, places)];
  }, [timeline, proposals, places, saved.items]);
  const rows = useMemo(() => groupTools(items), [items]);
  const talked = items.some((i) => i.kind === "prompt" || i.kind === "assistant");
  const { scroller, content, atEnd, toEnd, onScroll } = useStickToEnd(items);

  const notify = (title: string, description: string) =>
    onNotify?.({ title, description, type: "success" });

  const attempt = async (task: () => Promise<void>): Promise<boolean> => {
    setError(null);
    setBusy(true);
    try {
      await task();
      return true;
    } catch (err) {
      setError({ text: whyNotSaved(err), about: null });
      return false;
    } finally {
      setBusy(false);
    }
  };

  const send = async () => {
    const text = draft.text.trim();
    if (!agent || !text || streaming || isChecking) return;
    const activePoints = message.points().filter(({ isLoose }) => !isLoose);
    const { sent, left } = tearOff(draft);
    const changed = changes.current;
    const before = lastPrompt.current;
    let isChecked = !picked?.attachment;
    const onSent = props.onSending?.(isChecked ? [] : changed);
    let failed = true;
    let isAsked = false;
    setError(null);
    forgetHeard();
    setPointWarnings([]);
    litPoint.clearAll();
    setDraft(left);
    // The agent may move the map again, and a click there picks.
    props.point?.onChange(false);
    setStreaming(true);
    toEnd();
    // Send is replaced while streaming, which would drop focus and leave Esc unheard.
    inputRef.current?.focus();
    try {
      const fetched = new Map<string, Promise<MapLook>>();
      const readMap = (mapId: string) => {
        const known = fetched.get(mapId);
        if (known) return known;
        const next = inTime(readLatest(source, mapId));
        fetched.set(mapId, next);
        return next;
      };
      const needsCheck = Boolean(picked?.attachment) || activePoints.length > 0;
      const runChecks = async () => {
        let about: Attachment | null = null;
        if (picked?.attachment) {
          about = await picked.check(readMap);
          const { proposals, headRev } = latest.current;
          const isWaiting = ({ suggestionId }: Changes) =>
            suggestionId === null ||
            proposals.some((p) => p.id === suggestionId && evaluateProposal(p, headRev).eligible);
          if (!changed.every(isWaiting)) throw new Error(SETTLED);
          isChecked = true;
        }
        const checked =
          activePoints.length > 0
            ? await checkPoints(activePoints, schemas, readMap)
            : { attachments: [], warnings: [] };
        return { about, checked };
      };
      let attachments = [...sent.attachments];
      if (needsCheck) {
        const stopped = new Promise<never>((_, reject) => {
          stopCheck.current = () => reject({ code: TURN_CANCELLED, message: "Stopped" });
        });
        const { about, checked } = await Promise.race([runChecks(), stopped]).finally(() => {
          stopCheck.current = null;
        });
        if (checked.warnings.length > 0) setPointWarnings(checked.warnings);
        const rest = [...checked.attachments, ...sent.attachments];
        if (about) {
          const isOther = (item: Attachment) => attachmentKey(item) !== attachmentKey(about);
          attachments = [about, ...changed, ...rest.filter(isOther)];
        } else {
          attachments = rest;
        }
      }
      const prompt = withContext(text, attachments);
      isAsked = true;
      const reply = await agent.sendMessage({ project_id: projectId, prompt });
      failed = false;
      if (reply.usage) usage.heard(used, reply.usage);
    } catch (err) {
      // A reply that failed or was stopped has still used some of the plan, and brings no numbers.
      if (isAsked && used) usage.read(used);
      const { code, message } = parseErrorPayload(err);
      // It comes back to be sent again once signed in.
      const signedOut = code === "AGENT_SIGNED_OUT" ? agentStatus?.cli : null;
      setDraft((now) => {
        const isBlank = now.text.trim() === "" && now.attachments.length === 0;
        // Nothing else shows a message that was never recorded.
        const isKept = !signedOut && !isBlank && lastPrompt.current > before;
        return isKept ? now : joinDrafts(sent, now);
      });
      if (code === TURN_CANCELLED) return;
      forgetHeard();
      const about = isChecked ? null : subject.current;
      if (!signedOut) return setError({ text: message, about });
      const fix = <SignInFix kind={signedOut} after=", then send it again" />;
      setError({ title: "Sign in again.", text: fix, about, signIn: signedOut });
    } finally {
      onSent?.(failed);
      setStreaming(false);
    }
  };
  const stop = () => {
    if (stopCheck.current) stopCheck.current();
    else if (streaming) void agent?.cancelTurn();
  };
  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    if (e.key !== "Escape" || e.repeat || !streaming || props.escapeCloses || e.defaultPrevented)
      return;
    e.preventDefault();
    stop();
  };

  /** `version` is missing for a checkpoint, as its new version isn't told apart from any other. */
  const restore = (label: string, task: () => Promise<number>, version?: number) =>
    onBeforeRestore(
      () =>
        void attempt(async () => {
          const next = await task();
          await onCommitted?.(next);
          notify("Version restored", `${label} is now saved as ${formatVersionLabel(next)}.`);
        }),
      version,
    );

  const saveCheckpoint = (rev: number) => (name: string) =>
    attempt(async () => {
      const label = name || formatVersionLabel(rev);
      await client.invokeCommand("checkpoint_pin", { project_id: projectId, rev, label });
      notify("Checkpoint saved", `${label} (${formatVersionLabel(rev)})`);
    });

  const lastSaved = rows.reduce((at, row, i) => (row.kind === "revision" ? i : at), -1);
  const needsLoadLatest = onLoadLatest && (loadedRev === null || loadedRev < headRev);

  // The desktop window has no way to open a browser page, so it hands over the address.
  const copyLink = useCallback(
    (href: string) => {
      navigator.clipboard.writeText(href).then(
        () => onNotify?.({ title: "Link copied", description: href, type: "info" }),
        () => onNotify?.({ title: "Link not copied", description: href, type: "error" }),
      );
    },
    [onNotify],
  );

  const renderRow = (row: Row, index: number): ReactNode => {
    switch (row.kind) {
      case "prompt": {
        const { text, attachments } = splitPrompt(row.text);
        return (
          <div className="crt-chat-prompt">
            <span className="crt-sr-only">You</span>
            <p>{text}</p>
            {attachments.length > 0 && (
              <ul className="crt-attachments" aria-label="Attached">
                {attachments.map((attachment, i) => (
                  // biome-ignore lint/suspicious/noArrayIndexKey: two can say the same, and none move.
                  <li key={i} className="crt-attachment">
                    {attachment}
                  </li>
                ))}
              </ul>
            )}
          </div>
        );
      }
      case "assistant":
        return (
          row.text && (
            <ChatMarkdown text={row.text} onLink={client.mode === "tauri" ? copyLink : undefined} />
          )
        );
      case "tools":
        return (
          <>
            <ToolStrip tools={row.tools} schemas={schemas} />
            {props.links?.openOnMap && (
              <LookedAt
                client={client}
                projectId={projectId}
                headRev={headRev}
                tools={row.tools}
                isGrowing={isAnswering && row === rows.at(-1)}
                onOpen={props.links.openOnMap}
              />
            )}
          </>
        );
      case "stopped":
        return (
          <p className="crt-chat-aside">{row.chatEnded ? `Stopped. ${STARTS_OVER}` : "Stopped"}</p>
        );
      case "error": {
        const said = row.message.replace(/\.?$/, ".");
        return (
          <SlimAlert tone="danger" isQuiet title="The agent couldn't finish.">
            {row.chatEnded && !/next message|new chat/i.test(said)
              ? `${said} ${STARTS_OVER}`
              : row.message}
          </SlimAlert>
        );
      }
      case "proposal":
        return row.proposal ? (
          <ChatProposalCard
            client={client}
            projectId={projectId}
            headRev={headRev}
            romSize={props.romSize}
            proposal={row.proposal}
            proposals={proposals}
            schemas={schemas}
            checkpoints={saved.items}
            links={props.links}
            adjustments={props.adjustments}
            onCommitted={onCommitted}
            onBeforeCommit={onBeforeCommit}
            onUnsavedChange={props.onUnsavedChange}
          />
        ) : (
          <p className="crt-chat-aside">Loading a suggestion…</p>
        );
      case "revision": {
        const version = formatVersionLabel(row.rev);
        const newest = index === lastSaved && row.rev === headRev;
        return (
          <Milestone
            label={`Saved as ${version}`}
            busy={busy}
            onLoadLatest={newest && needsLoadLatest ? onLoadLatest : undefined}
            restore={
              row.rev < headRev
                ? {
                    label: `Restore ${version}`,
                    run: () =>
                      restore(
                        version,
                        () => restoreRevision(client, projectId, row.rev, headRev),
                        row.rev,
                      ),
                  }
                : undefined
            }
            onSaveCheckpoint={saveCheckpoint(row.rev)}
          />
        );
      }
      case "checkpoint": {
        const { id, rev, label } = row.checkpoint;
        return (
          <Milestone
            label={
              <>
                <bdi>{label}</bdi> · {formatVersionLabel(rev)}
              </>
            }
            busy={busy}
            restore={
              rev < headRev
                ? {
                    label: `Restore ${label}`,
                    run: () =>
                      restore(label, () => restoreCheckpoint(client, projectId, id, headRev)),
                  }
                : undefined
            }
          />
        );
      }
    }
  };

  const offered = isChecking ? undefined : props.onSetUpAgent;
  const setUp = agent && agentStatus?.configured === false ? offered : undefined;
  const agentMenu = agent && !isChecking && props.cliAgents && (
    <AgentMenu
      agents={props.cliAgents}
      status={agentStatus}
      onStatus={(next) => {
        setError(null);
        props.onAgentStatus?.(next);
      }}
      onSettings={() => props.onSetUpAgent?.()}
      onError={(text) => setError({ text, about: null })}
      losesChat={talked}
      busy={streaming}
      usage={usage}
    />
  );
  // Said before anything is sent, as a send would only come back.
  const signedOut = used && heard[used]?.state.status === "signed_out" && used;
  // A sign-in asked of an agent you have left is not yours to do now.
  const failure = error?.signIn && error.signIn !== used ? null : error;
  const notice =
    failure ??
    (signedOut ? { title: "Sign in again.", text: <SignInFix kind={signedOut} /> } : null);
  // Hidden once anything is typed, so a starter never replaces the user's words.
  const isHidden = streaming || draft.text !== "";
  const isEmpty = rows.length === 0;
  const choose = (text: string) => {
    setDraft((now) => ({ ...now, text }));
    inputRef.current?.focus();
  };
  const mark = picked?.picked?.mark;
  const starters =
    isSetUp &&
    (picked?.picked
      ? props.canEdit &&
        mark && (
          <PickStarters
            key={markKey(mark)}
            {...source}
            mark={mark}
            isHidden={isHidden}
            onChoose={choose}
          />
        )
      : isEmpty && <Starters starters={STARTERS} isHidden={isHidden} onChoose={choose} />);
  return (
    <main className="crt-chat-pane" aria-label="Agent chat" tabIndex={-1} onKeyDown={onKeyDown}>
      <div ref={scroller} className="crt-chat-scroll" onScroll={onScroll}>
        <div
          ref={content}
          className="crt-chat-feed"
          data-live={live}
          role="log"
          aria-label="Conversation"
        >
          {isEmpty && (
            <div className="crt-chat-empty">
              <h2 className="crt-voice-names">
                {props.projectTitle
                  ? `What should change in ${props.projectTitle}?`
                  : "What should change?"}
              </h2>
              <p>
                {agent
                  ? "Ask for it here. The agent suggests changes, and nothing is saved until you approve."
                  : "Chat runs in the desktop app. The tools on the left still work here."}
              </p>
              {setUp && (
                <Button variant="primary" onClick={setUp}>
                  Set up an agent
                </Button>
              )}
              {starters}
            </div>
          )}
          {rows.map((row, i) => (
            <div key={row.id} className="crt-chat-row" data-kind={row.kind}>
              {renderRow(row, i)}
            </div>
          ))}
          {streaming && rows.at(-1)?.kind !== "assistant" && (
            <p className="crt-chat-aside">Working…</p>
          )}
        </div>
      </div>
      <div className="crt-chat-foot">
        {!atEnd && (
          <Button
            variant="secondary"
            size="sm"
            className="crt-chat-latest crt-arrive"
            onClick={toEnd}
          >
            Go to latest
          </Button>
        )}
        {pointWarnings.length > 0 && (
          <SlimAlert
            tone="warning"
            title={
              pointWarnings.length === 1 ? "A point wasn't sent." : "Some points weren't sent."
            }
            actions={
              <Button
                variant="ghost"
                size="sm"
                onClick={() => {
                  setPointWarnings([]);
                  inputRef.current?.focus();
                }}
              >
                Dismiss
              </Button>
            }
          >
            {pointWarnings.join(" ")}
          </SlimAlert>
        )}
        {notice && (
          <SlimAlert
            tone="danger"
            title={notice.title ?? "That didn't work."}
            actions={
              <Button
                variant="ghost"
                size="sm"
                onClick={() => {
                  setError(null);
                  forgetHeard();
                  inputRef.current?.focus();
                }}
              >
                Dismiss
              </Button>
            }
          >
            {notice.text}
          </SlimAlert>
        )}
        <LimitNotice limits={usage.plan?.limits ?? []} />
        {!isEmpty && starters}
        <Composer
          client={client}
          projectId={projectId}
          romSize={props.romSize ?? 0}
          schemas={schemas}
          draft={draft}
          onDraftChange={setDraft}
          inputRef={inputRef}
          point={isSetUp ? props.point : undefined}
          points={points}
          onRemovePoint={(n) => removePoints(message, [n])}
          picked={
            picked &&
            map &&
            props.onMap && (
              <MapChip
                {...source}
                map={map}
                onMap={props.onMap}
                proposals={proposals}
                adjustments={props.adjustments}
                pick={picked}
                shown={changes}
                onLeaveOut={() => inputRef.current?.focus()}
              />
            )
          }
          streaming={streaming}
          onSend={() => void send()}
          onStop={stop}
          agentStatus={agentStatus}
          agentMenu={agentMenu}
          isChecking={isChecking}
          onSetUpAgent={agent && !agentMenu ? offered : undefined}
          onNewChat={
            agent && talked
              ? () =>
                  void attempt(async () => {
                    setPointWarnings([]);
                    await agent.newChat(projectId);
                    inputRef.current?.focus();
                  })
              : undefined
          }
        />
      </div>
    </main>
  );
}
