import { Button, Input, Popover, RadioGroup } from "@kb.ui/react";
import {
  type ComponentProps,
  type KeyboardEvent,
  type RefObject,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import type { CliAgentAccess } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { AgentStatus, CliAgent, CliKind, CliModel, Effort } from "../ipc/types";
import { isComposing } from "../shell/useShortcuts";
import { Glide } from "../ui/Glide";
import { OWN_DEFAULT, modelChoices, stateLine } from "./AgentPicker";
import { UsageSection } from "./UsageSection";
import { BILLED, CLI_KINDS, CLI_NAMES, EFFORT_NAMES, agentLabel, effortFor } from "./agents";
import type { useUsage } from "./useUsage";

type Looks = Partial<Record<CliKind, CliAgent>>;

const NO_MODELS: CliAgent["models"] = [];
const DEFAULT_EFFORT = "default";
/** A choice ends the chat, so arrows only move. A plain radio chooses when it gets the focus. */
const CHOOSES_WHEN_PRESSED: Pick<
  ComponentProps<typeof RadioGroup.Item>,
  "onFocus" | "onKeyDown"
> = {
  onFocus: (e) => e.preventBaseUIHandler(),
  onKeyDown: (e) => {
    if (e.key === "Enter" && !e.repeat) e.currentTarget.click();
  },
};

/** The model in use, as its agent lists it. Null while that agent isn't ready. */
function modelInUse(looks: Looks, status: AgentStatus | null) {
  const found = status?.cli && looks[status.cli];
  if (!found || found.state.status !== "ready") return null;
  const { options, value } = modelChoices(found.models, status.model);
  const name = options.find((option) => option.value === value)?.label ?? value;
  return { value, name, listed: found.models.find(({ id }) => id === value) };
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
  /** How much of the plan and of this chat is used. */
  readonly usage?: ReturnType<typeof useUsage>;
}

/** The agent, model and effort beside the message box, and a short way to change them. */
export function AgentMenu(props: AgentMenuProps) {
  const { agents, status, onStatus, onSettings, onError, losesChat, busy = false, usage } = props;
  const used = status?.cli ?? null;
  const [open, setOpen] = useState(false);
  const [browsed, setBrowsed] = useState<CliKind>("claude_code");
  const [lostEffort, setLostEffort] = useState(false);
  const [room, setRoom] = useState(false);
  const [looks, setLooks] = useState<Looks>({});
  // Held while the picker is open, so no row moves under the pointer.
  const [listed, setListed] = useState<Looks | null>(null);
  const search = useRef<HTMLInputElement>(null);
  const said = busy
    ? "You can switch once the reply ends."
    : losesChat && "Changing any of these starts a new chat.";
  const look = useCallback(
    async (kind: CliKind) => {
      const found = await agents.check(kind).catch(() => undefined);
      setLooks((prev) => ({ ...prev, [kind]: found }));
      return [kind, found] as const;
    },
    [agents],
  );
  // The agent's list gives the model in use its name.
  useEffect(() => {
    if (used) look(used);
  }, [used, look]);
  const readPlan = usage?.read;
  useEffect(() => {
    if (open && used) readPlan?.(used);
  }, [open, used, readPlan]);
  // Also held for an agent put in use while open. It stays held once the answer is in.
  if (open && used && usage && usage.plan?.status !== "no_plan_limit" && !room) setRoom(true);

  const named = modelInUse(looks, status);
  const label = agentLabel(status, named && named.value !== OWN_DEFAULT ? named.name : undefined);
  const shown = status?.effort ? `${label} · ${EFFORT_NAMES[status.effort]}` : label;

  const opening = useRef(0);
  const list = () => {
    const turn = ++opening.current;
    setBrowsed(used ?? "claude_code");
    setLostEffort(false);
    // Held while the picker is open, like the list.
    setRoom(used !== null && usage?.plan?.status !== "no_plan_limit");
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

  const latest = useRef({ status, busy });
  latest.current = { status, busy };
  const saving = useRef(Promise.resolve());
  const failures = useRef(0);
  const picks = useRef(0);
  // Shown as chosen until the picks are saved: a radio that is still chosen can't be picked again.
  const [askedEffort, setAskedEffort] = useState<Effort | null>();
  /** One at a time, each on top of what the one before it saved. A failure or a reply drops the rest. */
  const save = (change: Partial<Pick<AgentStatus, "cli" | "model" | "effort">>) => {
    const before = failures.current;
    const turn = ++picks.current;
    if (change.effort !== undefined) setAskedEffort(change.effort);
    saving.current = saving.current.then(async () => {
      const { status: now, busy } = latest.current;
      const { cli, model = null } = { ...now, ...change };
      if (!cli || busy || failures.current !== before) return;
      const models = listed?.[cli]?.models ?? NO_MODELS;
      const isInUse =
        now?.cli === cli &&
        modelChoices(models, model).value === modelChoices(models, now.model).value;
      // An effort belongs to the agent it was chosen for.
      if (change.effort === undefined ? isInUse : now?.cli !== used) return;
      const asked = now && { ...now, ...change, cli: now.cli };
      const effort = effortFor(asked, cli, models, model);
      setLostEffort(Boolean(asked?.effort) && !effort);
      try {
        const next = await agents.choose(cli, model, effort);
        latest.current = { ...latest.current, status: next };
        onStatus(next);
      } catch (err) {
        failures.current++;
        // The reason shows in the chat, behind this.
        setOpen(false);
        onError(parseErrorPayload(err).message);
      }
    });
    saving.current = saving.current.then(() => {
      if (turn === picks.current) setAskedEffort(undefined);
    });
  };

  const current = listed && modelInUse(listed, status);
  const trouble = listed && whyNot(listed[browsed]);
  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (next) list();
      }}
    >
      <Popover.Trigger
        render={
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="crt-agent-trigger"
            aria-label={shown ? `Change agent or model: ${shown}` : undefined}
          />
        }
      >
        <span className="crt-voice-counts">{shown ?? "Set up an agent"}</span>
      </Popover.Trigger>
      <Popover.Content
        side="top"
        align="start"
        className="crt-agent-picker crt-voice-reads"
        data-theme="dark"
        aria-label="Agent, model and effort"
        initialFocus={search}
      >
        <Popover.Header>
          <RadioGroup
            label="Models from"
            visuallyHidden
            appearance="segmented"
            selectionTone="neutral"
            value={browsed}
            onValueChange={(value) => {
              const kind = CLI_KINDS.find((one) => one === value);
              if (kind) setBrowsed(kind);
            }}
          >
            {CLI_KINDS.map((kind) => (
              <RadioGroup.Item key={kind} value={kind}>
                {CLI_NAMES[kind]}
              </RadioGroup.Item>
            ))}
          </RadioGroup>
        </Popover.Header>
        <ModelList
          key={browsed}
          kind={browsed}
          looks={listed}
          status={status}
          busy={busy}
          search={search}
          onPick={(value) => save({ cli: browsed, model: value === OWN_DEFAULT ? null : value })}
        />
        <Popover.Footer>
          {/* Outside the list, which is new for each agent: only a region already there is read out. */}
          <output className="crt-sr-only">{trouble && `${CLI_NAMES[browsed]}: ${trouble}`}</output>
          {current && (
            <EffortRow
              model={current.listed}
              name={
                used && used !== browsed ? `${CLI_NAMES[used]} · ${current.name}` : current.name
              }
              saved={askedEffort === undefined ? (status?.effort ?? null) : askedEffort}
              busy={busy}
              onPick={(effort) => save({ effort })}
            />
          )}
          <output className="wb-palette-meta">{lostEffort && "Effort is back to Default."}</output>
          {said && <Popover.Description className="wb-palette-meta">{said}</Popover.Description>}
          {usage && (
            <UsageSection kind={used} plan={usage.plan} room={room} tokens={usage.tokens} />
          )}
          <Popover.Close
            render={<Button type="button" variant="ghost" size="sm" />}
            onClick={onSettings}
          >
            Agent settings…
          </Popover.Close>
        </Popover.Footer>
      </Popover.Content>
    </Popover>
  );
}

interface ModelListProps {
  readonly kind: CliKind;
  /** Null while the agents are checked. */
  readonly looks: Looks | null;
  readonly status: AgentStatus | null;
  readonly busy: boolean;
  readonly search: RefObject<HTMLInputElement | null>;
  readonly onPick: (value: string) => void;
}

/** One agent's models. The search box and the list share one place for the keyboard. */
function ModelList({ kind, looks, status, busy, search, onPick }: ModelListProps) {
  const [query, setQuery] = useState("");
  const [active, setActive] = useState<string | null>(null);
  const id = useId();
  const activeRow = useRef<HTMLDivElement>(null);
  const found = looks?.[kind];
  const ready = found?.state.status === "ready" ? found.state : null;
  const isReady = ready !== null;
  // biome-ignore lint/correctness/useExhaustiveDependencies: each search brings its first row, the one Enter picks, into view.
  useLayoutEffect(() => {
    if (isReady) activeRow.current?.scrollIntoView?.({ block: "center" });
  }, [isReady, query]);

  const isUsed = status?.cli === kind;
  const models = found?.models ?? NO_MODELS;
  const { options, value } = modelChoices(models, isUsed ? status.model : null);
  const wanted = query.trim().toLowerCase();
  const rows = !ready
    ? []
    : options
        .map((option) => {
          const isOwn = option.value === OWN_DEFAULT;
          const isListed = isOwn || models.some((model) => model.id === option.value);
          return {
            ...option,
            about: [BILLED[ready.billing], !isListed && "no longer listed"]
              .filter(Boolean)
              .join(" · "),
            text: `${option.label} ${isOwn ? "" : option.value}`.toLowerCase(),
            checked: isUsed && option.value === value,
          };
        })
        .filter(({ text }) => text.includes(wanted));
  const place = rows.findIndex((row) =>
    active === null ? !wanted && row.checked : row.value === active,
  );
  const at = Math.max(0, place);
  const optionId = (index: number) => `${id}-${index}`;
  const pick = (row: (typeof rows)[number] | undefined) => {
    if (!row) return;
    setActive(row.value);
    if (!busy) onPick(row.value);
  };
  const keyboard = {
    "aria-activedescendant": rows.length > 0 ? optionId(at) : undefined,
    onKeyDown: (e: KeyboardEvent<HTMLElement>) => {
      if (isComposing(e.nativeEvent)) return;
      const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
      const isPick = e.key === "Enter" || (e.key === " " && e.target !== search.current);
      if (!step && !isPick) return;
      e.preventDefault();
      if (step) {
        const next = (at + step + rows.length) % rows.length;
        setActive(rows[next]?.value ?? null);
        document.getElementById(optionId(next))?.scrollIntoView?.({ block: "nearest" });
      } else if (!e.repeat) pick(rows[at]);
    },
  };
  const count = `${rows.length || "No"} ${rows.length > 1 ? "models match" : "model matches"}.`;

  return (
    <>
      <Popover.Header>
        <Input
          ref={search}
          label="Find a model"
          visuallyHidden
          size="sm"
          placeholder="Find a model"
          role="combobox"
          aria-expanded={rows.length > 0}
          aria-controls={id}
          aria-autocomplete="list"
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setActive(null);
          }}
          {...keyboard}
        />
        <output className={rows.length > 0 ? "crt-sr-only" : "wb-palette-meta"}>
          {isReady && wanted && count}
        </output>
      </Popover.Header>
      {rows.length > 0 ? (
        <Popover.Body
          id={id}
          // biome-ignore lint/a11y/useSemanticElements: a select can't sit under a search box.
          role="listbox"
          tabIndex={0}
          aria-label={`Models for ${CLI_NAMES[kind]}`}
          className="crt-glides"
          {...keyboard}
        >
          {rows.map((row, i) => (
            // biome-ignore lint/a11y/useKeyWithClickEvents: the list and the search box hear the keys.
            <div
              key={row.value}
              ref={i === at ? activeRow : undefined}
              id={optionId(i)}
              // biome-ignore lint/a11y/useSemanticElements: an option needs a select around it.
              role="option"
              tabIndex={-1}
              aria-selected={row.checked}
              aria-disabled={busy || undefined}
              data-active={i === at || undefined}
              className="crt-mention"
              // The search box hears the keys. The browser would focus the row instead.
              onMouseDown={(e) => {
                e.preventDefault();
                search.current?.focus();
              }}
              onClick={() => pick(row)}
            >
              <span>{row.label}</span>
              {row.about && (
                <>
                  {" "}
                  <span className="wb-palette-meta">{row.about}</span>
                </>
              )}
            </div>
          ))}
          <Glide to="[data-active]" className="crt-mention-mark" />
        </Popover.Body>
      ) : (
        <Popover.Body id={id}>
          {!looks && <p>Checking your agents…</p>}
          {looks && !isReady && <p>{whyNot(found)}</p>}
        </Popover.Body>
      )}
    </>
  );
}

/** Why an agent has no models to list, in the words of Agent settings. Null when it is ready. */
function whyNot(found: CliAgent | undefined): string | null {
  if (found?.state.status === "ready") return null;
  const { words } = stateLine({ look: found ?? { failed: "" }, waiting: null });
  const reason = found?.state.status === "unusable" && found.state.reason;
  return [`${words}.`, reason, "Agent settings shows what to do."].filter(Boolean).join(" ");
}

interface EffortRowProps {
  /** Undefined for a model its agent no longer lists. */
  readonly model: CliModel | undefined;
  /** With its agent's name while another agent's models are shown. */
  readonly name: string;
  readonly saved: Effort | null;
  readonly busy: boolean;
  readonly onPick: (effort: Effort | null) => void;
}

/** How hard the model in use thinks, from the levels it lists. */
function EffortRow({ model, name, saved, busy, onPick }: EffortRowProps) {
  const own = model?.defaultEffort;
  const levels = model?.efforts ?? [];
  const gone = saved !== null && !levels.includes(saved) ? saved : null;
  if (levels.length === 0 && !gone)
    return <p className="wb-palette-meta">{name} has no effort setting.</p>;
  return (
    <RadioGroup
      label={`Effort for ${name}`}
      appearance="segmented"
      selectionTone="neutral"
      disabled={busy}
      value={saved ?? DEFAULT_EFFORT}
      onValueChange={(value) => onPick(levels.find((level) => level === value) ?? null)}
    >
      <RadioGroup.Item value={DEFAULT_EFFORT} {...CHOOSES_WHEN_PRESSED}>
        {own ? `Default (${EFFORT_NAMES[own].toLowerCase()})` : "Default"}
      </RadioGroup.Item>
      {levels.map((level) => (
        <RadioGroup.Item key={level} value={level} {...CHOOSES_WHEN_PRESSED}>
          {EFFORT_NAMES[level]}
        </RadioGroup.Item>
      ))}
      {gone && (
        <RadioGroup.Item value={gone} {...CHOOSES_WHEN_PRESSED}>
          {EFFORT_NAMES[gone]} (no longer listed)
        </RadioGroup.Item>
      )}
    </RadioGroup>
  );
}
