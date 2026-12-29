import { Button, Textarea, ToggleButton } from "@kb.ui/react";
import {
  type Dispatch,
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
  type SetStateAction,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import type { StudioClient } from "../ipc/client";
import type { AgentStatus, EntitySchema } from "../ipc/types";
import { type MapPoint, litPoint } from "../map/points";
import { useEntitySearch } from "../shell/useEntitySearch";
import { ActionTooltip } from "../ui/ActionTooltip";
import { Glide } from "../ui/Glide";
import { agentLabel } from "./agents";
import {
  type Attachment,
  type Mention,
  activeMention,
  attachmentKey,
  attachmentLabel,
  parseByteRange,
} from "./context";
import { typeOver } from "./points";

/** Leads to the map instead of attaching anything. */
const POINT = "Point on the map" as const;
const HITS_PER_KIND = 5;

export interface Draft {
  readonly text: string;
  readonly attachments: readonly Attachment[];
  /** What was pointed at on the map. */
  readonly points?: readonly MapPoint[];
}

export interface ComposerProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly romSize: number;
  readonly schemas: readonly EntitySchema[];
  readonly draft: Draft;
  readonly onDraftChange: Dispatch<SetStateAction<Draft>>;
  readonly inputRef: RefObject<HTMLTextAreaElement | null>;
  readonly streaming: boolean;
  readonly onSend: () => void;
  readonly onStop: () => void;
  readonly agentStatus: AgentStatus | null;
  readonly onSetUpAgent?: () => void;
  /** Takes the place of the setup button. */
  readonly agentMenu?: ReactNode;
  /** Holds Send while first use is asking the agents. */
  readonly isChecking?: boolean;
  /** Pointing on the map, where there is one. */
  readonly point?: {
    readonly isOn: boolean;
    readonly onChange: (on: boolean) => void;
    readonly offReason?: string | undefined;
  };
  /** What was pointed at and is in the text, each with its number. */
  readonly points?: readonly Attachment[];
  readonly onRemovePoint?: (n: number) => void;
  /** What goes with the message without being attached to it. */
  readonly picked?: ReactNode;
  /** Absent while there is no conversation to clear. */
  readonly onNewChat?: () => void;
}

function fitText(input: HTMLTextAreaElement | null) {
  if (!input) return;
  input.style.height = "auto";
  input.style.height = `${input.scrollHeight}px`;
}

export function Composer(props: ComposerProps) {
  const { client, projectId, romSize, schemas, draft, onDraftChange, inputRef } = props;
  const { streaming, onSend, onStop, agentStatus, point, points = [] } = props;
  const agentName = agentLabel(agentStatus);
  const [mention, setMention] = useState<Mention | null>(null);
  const [active, setActive] = useState(0);
  const attachmentsListRef = useRef<HTMLUListElement>(null);
  const listId = useId();
  const enabled = client.agent !== undefined;

  useEffect(() => {
    const sync = () => {
      const lit = litPoint.any();
      const items = attachmentsListRef.current?.querySelectorAll<HTMLElement>("[data-point]") ?? [];
      for (const item of items)
        item.toggleAttribute("data-lit", Number(item.dataset.point) === lit);
    };
    sync();
    const stop = litPoint.subscribe(sync);
    return () => {
      stop();
      litPoint.clearAll();
    };
  }, []);

  useEffect(() => {
    const activeNums = new Set(points.flatMap((p) => ("n" in p && p.n ? [p.n] : [])));
    litPoint.prune(activeNums);
  }, [points]);

  const syncTextPoint = (text: string, caret: number | null) => {
    if (caret === null) return litPoint.set("text", null);
    const activeNums = new Set(points.flatMap((p) => ("n" in p && p.n ? [p.n] : [])));
    const readAt = (pos: number) => {
      const ch = text.charCodeAt(pos);
      const n = ch >= 0x2460 && ch <= 0x2468 ? ch - 0x245f : null;
      return n !== null && activeNums.has(n) ? n : null;
    };
    litPoint.set("text", readAt(caret) ?? readAt(caret - 1));
  };

  const range = mention && parseByteRange(mention.query, romSize);
  const search = useEntitySearch({
    client,
    projectId: mention ? projectId : null,
    schemas,
    query: mention?.query ?? "",
    limit: HITS_PER_KIND,
  });
  const offersPoint =
    point &&
    !point.offReason &&
    mention &&
    POINT.toLowerCase().startsWith(mention.query.toLowerCase());
  const options: readonly (Attachment | typeof POINT)[] = mention
    ? [
        ...(offersPoint ? ([POINT] as const) : []),
        ...(range ? [range] : []),
        ...(search.status === "ready"
          ? search.hits.map((hit) => ({ kind: "entity" as const, ...hit }))
          : []),
      ]
    : [];
  const picked = options[Math.min(active, options.length - 1)];
  const optionId = (index: number) => `${listId}-${index}`;
  const showList = mention !== null && (options.length > 0 || search.status === "searching");

  // biome-ignore lint/correctness/useExhaustiveDependencies: the text is what changes the height.
  useLayoutEffect(() => fitText(inputRef.current), [draft.text, inputRef]);
  useEffect(() => {
    const input = inputRef.current;
    if (!input || typeof ResizeObserver === "undefined") return;
    let width = input.clientWidth;
    // In a narrower box the same text takes more lines.
    const sizes = new ResizeObserver(() => {
      if (input.clientWidth === width) return;
      width = input.clientWidth;
      fitText(input);
    });
    sizes.observe(input);
    return () => sizes.disconnect();
  }, [inputRef]);

  const readMention = (text: string, caret: number | null) => {
    setMention(caret === null ? null : activeMention(text, caret));
    setActive(0);
  };

  const startPointing = () => {
    // From here it opens the map, so this is where the keyboard comes back to.
    inputRef.current?.focus();
    point?.onChange(true);
  };
  const attach = (item: Attachment | typeof POINT) => {
    if (!mention) return;
    if (item === POINT) {
      const { start, query } = mention;
      if (inputRef.current) typeOver(inputRef.current, "", start, start + 1 + query.length);
      setMention(null);
      return startPointing();
    }
    const { text, attachments } = draft;
    const before = text.slice(0, mention.start);
    const after = text.slice(mention.start + 1 + mention.query.length);
    onDraftChange({
      ...draft,
      text: before + after.trimStart(),
      attachments: attachments.some((p) => attachmentKey(p) === attachmentKey(item))
        ? attachments
        : [...attachments, item],
    });
    setMention(null);
    inputRef.current?.focus();
  };

  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    // Enter also accepts a word in an input method, which must not send.
    if (e.nativeEvent.isComposing) return;
    // Held since it chose a starter, or too long. Only a press sends or attaches.
    if (e.key === "Enter" && e.repeat && !e.shiftKey) {
      e.preventDefault();
      return;
    }
    if (mention && e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      setMention(null);
      return;
    }
    if (picked) {
      const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
      if (step) {
        e.preventDefault();
        const next =
          (Math.min(active, options.length - 1) + step + options.length) % options.length;
        setActive(next);
        document.getElementById(optionId(next))?.scrollIntoView?.({ block: "nearest" });
        return;
      }
      if (e.key === "Enter" || e.key === "Tab") {
        e.preventDefault();
        attach(picked);
        return;
      }
    }
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      onSend();
    }
  };

  return (
    <form
      className="crt-composer"
      onSubmit={(e) => {
        e.preventDefault();
        onSend();
      }}
    >
      {showList && (
        <div
          id={listId}
          // biome-ignore lint/a11y/useSemanticElements: a select can't be driven from the text box.
          role="listbox"
          tabIndex={-1}
          aria-label="Records and bytes to attach"
          className="crt-mentions crt-arrive"
        >
          {options.map((item, i) => (
            <div
              key={item === POINT ? item : attachmentKey(item)}
              id={optionId(i)}
              // biome-ignore lint/a11y/useSemanticElements: an option needs a select around it.
              role="option"
              tabIndex={-1}
              aria-selected={item === picked}
              className="crt-mention"
              // Keeps the caret in the message while the pick is made.
              onMouseDown={(e) => {
                e.preventDefault();
                attach(item);
              }}
            >
              {item === POINT ? (
                <span>{item}</span>
              ) : (
                <>
                  <span>{item.kind === "entity" ? item.label : attachmentLabel(item)}</span>
                  <span className="wb-palette-meta">
                    {item.kind === "entity" ? item.schemaLabel : "Bytes"}
                  </span>
                </>
              )}
            </div>
          ))}
          {options.length === 0 && <p className="wb-palette-meta">Searching…</p>}
          <Glide to='[aria-selected="true"]' className="crt-mention-mark" />
        </div>
      )}
      {props.picked}
      <Textarea
        ref={inputRef}
        label="Message"
        visuallyHidden
        rows={1}
        resize="none"
        className="crt-composer-field"
        value={draft.text}
        disabled={!enabled}
        placeholder={
          enabled ? "Ask for a change. Type @ to attach a record." : "Chat needs the desktop app"
        }
        aria-autocomplete="list"
        aria-controls={showList ? listId : undefined}
        aria-activedescendant={showList && picked ? optionId(options.indexOf(picked)) : undefined}
        onChange={(e) => {
          const text = e.target.value;
          onDraftChange((now) => ({ ...now, text }));
          readMention(text, e.target.selectionStart);
          syncTextPoint(text, e.target.selectionStart);
        }}
        onSelect={(e) => {
          const { value, selectionStart } = e.currentTarget;
          const next = activeMention(value, selectionStart);
          if (next?.start !== mention?.start || next?.query !== mention?.query) {
            readMention(value, selectionStart);
          }
          syncTextPoint(value, selectionStart);
        }}
        onBlur={() => {
          setMention(null);
          litPoint.set("text", null);
        }}
        onKeyDown={onKeyDown}
      />
      <div className="crt-composer-bar" data-points={points.length > 0}>
        {props.agentMenu}
        {props.isChecking && <output className="wb-palette-meta">Checking your agents…</output>}
        {props.onSetUpAgent && (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            aria-label={`Agent settings: ${agentName ?? "not set up"}`}
            onClick={props.onSetUpAgent}
          >
            <span className="crt-voice-counts">{agentName ?? "Set up an agent"}</span>
          </Button>
        )}
        {point &&
          (point.offReason ? (
            <ActionTooltip label={point.offReason}>
              <ToggleButton
                size="sm"
                pressed={false}
                aria-disabled="true"
                aria-description={point.offReason}
                data-disabled=""
                onPressedChange={() => {}}
              >
                Point
              </ToggleButton>
            </ActionTooltip>
          ) : (
            <ToggleButton
              size="sm"
              pressed={point.isOn}
              onPressedChange={(on) => (on ? startPointing() : point.onChange(false))}
            >
              Point
            </ToggleButton>
          ))}
        <ul ref={attachmentsListRef} className="crt-attachments" aria-label="Attached">
          {[...points, ...draft.attachments].map((item) => {
            const pointNum = "n" in item ? item.n : undefined;
            return (
              <li
                key={attachmentKey(item)}
                className="crt-attachment crt-arrive"
                data-point={pointNum}
                data-lit={pointNum !== undefined && litPoint.any() === pointNum ? "" : undefined}
                onPointerEnter={
                  pointNum !== undefined ? () => litPoint.set("uiHover", pointNum) : undefined
                }
                onPointerLeave={
                  pointNum !== undefined ? () => litPoint.set("uiHover", null) : undefined
                }
                onFocus={
                  pointNum !== undefined ? () => litPoint.set("uiFocus", pointNum) : undefined
                }
                onBlur={pointNum !== undefined ? () => litPoint.set("uiFocus", null) : undefined}
              >
                <span>{attachmentLabel(item)}</span>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  aria-label={`Remove ${attachmentLabel(item)}`}
                  onClick={() => {
                    const attachments = draft.attachments.filter((p) => p !== item);
                    if (pointNum !== undefined) {
                      litPoint.clearAll();
                      props.onRemovePoint?.(pointNum);
                    } else onDraftChange({ ...draft, attachments });
                    inputRef.current?.focus();
                  }}
                >
                  ×
                </Button>
              </li>
            );
          })}
        </ul>
        {props.onNewChat && (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={streaming}
            onClick={props.onNewChat}
          >
            New chat
          </Button>
        )}
        {streaming ? (
          <Button type="button" variant="secondary" size="sm" onClick={onStop}>
            Stop (Esc)
          </Button>
        ) : (
          <Button
            type="submit"
            variant="primary"
            size="sm"
            disabled={!enabled || props.isChecking || draft.text.trim() === ""}
          >
            Send
          </Button>
        )}
      </div>
    </form>
  );
}
