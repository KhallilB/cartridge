import { Button, Textarea } from "@kb.ui/react";
import {
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
  useEffect,
  useId,
  useLayoutEffect,
  useState,
} from "react";
import type { StudioClient } from "../ipc/client";
import type { AgentStatus, EntitySchema } from "../ipc/types";
import type { MapPoint } from "../map/points";
import { useEntitySearch } from "../shell/useEntitySearch";
import { Glide } from "../ui/Glide";
import {
  type Attachment,
  type Mention,
  activeMention,
  attachmentKey,
  attachmentLabel,
  parseByteRange,
} from "./context";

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
  readonly onDraftChange: (draft: Draft) => void;
  readonly inputRef: RefObject<HTMLTextAreaElement | null>;
  readonly streaming: boolean;
  readonly onSend: () => void;
  readonly onStop: () => void;
  readonly agentStatus: AgentStatus | null;
  readonly onSetUpAgent?: () => void;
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
  const { streaming, onSend, onStop, agentStatus } = props;
  const [mention, setMention] = useState<Mention | null>(null);
  const [active, setActive] = useState(0);
  const listId = useId();
  const enabled = client.agent !== undefined;

  const range = mention && parseByteRange(mention.query, romSize);
  const search = useEntitySearch({
    client,
    projectId: mention ? projectId : null,
    schemas,
    query: mention?.query ?? "",
    limit: HITS_PER_KIND,
  });
  const options: readonly Attachment[] = mention
    ? [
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

  const attach = (item: Attachment) => {
    if (!mention) return;
    const { text, attachments } = draft;
    const before = text.slice(0, mention.start);
    const after = text.slice(mention.start + 1 + mention.query.length);
    onDraftChange({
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
              key={attachmentKey(item)}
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
              <span>{item.kind === "entity" ? item.label : attachmentLabel(item)}</span>
              <span className="wb-palette-meta">
                {item.kind === "entity" ? item.schemaLabel : "Bytes"}
              </span>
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
          onDraftChange({ ...draft, text: e.target.value });
          readMention(e.target.value, e.target.selectionStart);
        }}
        onSelect={(e) => {
          const { value, selectionStart } = e.currentTarget;
          const next = activeMention(value, selectionStart);
          if (next?.start !== mention?.start || next?.query !== mention?.query) {
            readMention(value, selectionStart);
          }
        }}
        onBlur={() => setMention(null)}
        onKeyDown={onKeyDown}
      />
      <div className="crt-composer-bar">
        {props.onSetUpAgent && (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            aria-label={`Agent settings: ${agentStatus?.model ?? "not set up"}`}
            onClick={props.onSetUpAgent}
          >
            <span className="crt-voice-counts">{agentStatus?.model ?? "Set up an agent"}</span>
          </Button>
        )}
        <ul className="crt-attachments" aria-label="Attached">
          {draft.attachments.map((item) => (
            <li key={attachmentKey(item)} className="crt-attachment crt-arrive">
              <span>{attachmentLabel(item)}</span>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                aria-label={`Remove ${attachmentLabel(item)}`}
                onClick={() => {
                  const attachments = draft.attachments.filter((p) => p !== item);
                  onDraftChange({ ...draft, attachments });
                  inputRef.current?.focus();
                }}
              >
                ×
              </Button>
            </li>
          ))}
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
            disabled={!enabled || draft.text.trim() === ""}
          >
            Send
          </Button>
        )}
      </div>
    </form>
  );
}
