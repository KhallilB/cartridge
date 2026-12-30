import type { EntitySchema } from "../ipc/types";
import type { ChatItem } from "./model";

export type ToolItem = Extract<ChatItem, { kind: "tool" }>;

const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);

interface ToolCopy {
  readonly running: string;
  readonly done: string;
}

const COPY = new Map<string, ToolCopy>([
  ["project_get", { running: "Checking the project…", done: "Checked the project" }],
  ["entity_schemas", { running: "Checking the records…", done: "Checked what can be changed" }],
  ["entity_search", { running: "Searching…", done: "Searched" }],
  [
    "project_newest_openable",
    { running: "Looking for a version that opens…", done: "Looked for a version that opens" },
  ],
  ["entity_get", { running: "Reading records…", done: "Read a record" }],
  ["entity_get_batch", { running: "Reading records…", done: "Read records" }],
  ["entity_names", { running: "Looking up names…", done: "Looked up names" }],
  ["change_preview", { running: "Checking a change…", done: "Checked a change" }],
  ["map_look", { running: "Looking at a map…", done: "Looked at a map" }],
  ["entity_propose", { running: "Preparing a suggestion…", done: "Suggested a change" }],
  ["entity_batch_propose", { running: "Preparing a suggestion…", done: "Suggested a change" }],
  [
    "authoring_capabilities",
    { running: "Checking what can be authored…", done: "Checked authoring capabilities" },
  ],
  ["script_verbs", { running: "Checking script actions…", done: "Checked script actions" }],
  [
    "authoring_reconcile",
    { running: "Reconciling authoring bundle…", done: "Reconciled authoring bundle" },
  ],
  ["rom_read_region", { running: "Looking inside the game…", done: "Looked inside the game" }],
  ["rom_diff", { running: "Comparing versions…", done: "Compared versions" }],
  ["proposal_list", { running: "Checking suggestions…", done: "Checked suggestions" }],
  ["proposal_get", { running: "Checking a suggestion…", done: "Checked a suggestion" }],
  ["changes_propose", { running: "Preparing a suggestion…", done: "Suggested a change" }],
  ["changes_revert_propose", { running: "Preparing a suggestion…", done: "Suggested going back" }],
  [
    "checkpoint_pin_propose",
    { running: "Preparing a suggestion…", done: "Suggested a checkpoint" },
  ],
  [
    "checkpoint_rewind_propose",
    { running: "Preparing a suggestion…", done: "Suggested going back" },
  ],
  ["patch_apply_propose", { running: "Preparing a suggestion…", done: "Suggested a patch" }],
  ["patch_export", { running: "Exporting a patch…", done: "Exported a patch" }],
  ["checkpoint_list", { running: "Checking checkpoints…", done: "Checked checkpoints" }],
  ["revision_list", { running: "Checking versions…", done: "Checked versions" }],
  ["project_capabilities", { running: "Checking the project…", done: "Checked the project" }],
  ["workspace_get", { running: "Checking what is open…", done: "Checked what is open" }],
  ["agent_focus", { running: "Opening a record…", done: "Pointed to a record" }],
  ["ui_navigate", { running: "Opening a panel…", done: "Showed a panel" }],
  ["project_open", { running: "Opening a project…", done: "Opened a project" }],
  ["project_list", { running: "Checking the projects…", done: "Checked the projects" }],
  ["rom_library_list", { running: "Checking the library…", done: "Checked the library" }],
  ["rom_probe", { running: "Checking a game file…", done: "Checked a game file" }],
  ["events_poll", { running: "Checking what happened…", done: "Checked what happened" }],
  [
    "emu_reload_latest",
    { running: "Starting the latest version…", done: "Started the latest version" },
  ],
  ["emu_status", { running: "Checking the emulator…", done: "Checked the emulator" }],
  ["emu_capture_frame", { running: "Looking at the game…", done: "Looked at the game" }],
  ["emu_input", { running: "Pressing buttons…", done: "Pressed buttons" }],
  ["emu_step_frames", { running: "Playing a moment…", done: "Played a moment" }],
  ["emu_run_script", { running: "Playing the game…", done: "Played the game" }],
  ["emu_pause", { running: "Pausing or resuming…", done: "Paused or resumed the game" }],
  ["emu_set_speed", { running: "Changing the speed…", done: "Changed the speed" }],
  ["emu_save_state", { running: "Saving this moment…", done: "Saved a moment" }],
  ["emu_load_state", { running: "Going back to a moment…", done: "Went back to a saved moment" }],
  ["emu_read_wram", { running: "Reading the game's memory…", done: "Read the game's memory" }],
  ["scenario_run", { running: "Running a scenario…", done: "Ran a scenario" }],
  ["scenario_result", { running: "Reading a result…", done: "Read a scenario's result" }],
]);

const humanize = (tool: string) => {
  const words = tool.replace(/[_.\s]+/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1) || "Tool";
};

function recordsIn(result: unknown): readonly string[] {
  if (!isObj(result)) return [];
  const records = Array.isArray(result.records) ? result.records : [result.record];
  return records.flatMap((r) => (isObj(r) && typeof r.schema_id === "string" ? [r.schema_id] : []));
}

/** Says what a run of tool calls did, counted from their results rather than guessed. */
export function summarizeTools(
  tools: readonly ToolItem[],
  schemas: readonly EntitySchema[],
): string {
  const running = tools.findIndex((t) => t.status === "started");
  const current = tools[running];
  if (current) return COPY.get(current.tool)?.running ?? `${humanize(current.tool)}…`;

  const labelOf = (id: string) => schemas.find((s) => s.id === id)?.label ?? id;
  const reads = new Map<string, number>();
  const phrases = new Map<string, () => string>();
  const say = (text: string) => phrases.set(text, () => text);
  let failed = 0;
  let stopped = 0;
  let unconfirmed = 0;
  for (const { tool, status, result } of tools) {
    if (status === "error") failed += 1;
    else if (status === "stopped") stopped += 1;
    else if (status === "unconfirmed") unconfirmed += 1;
    else {
      // A preview returns records too, but what matters is that a change was tried.
      const read = tool === "change_preview" ? [] : recordsIn(result);
      for (const id of read) {
        reads.set(id, (reads.get(id) ?? 0) + 1);
        phrases.set(`read:${id}`, () => {
          const n = reads.get(id) ?? 0;
          return `Read ${n} ${n === 1 ? "record" : "records"} in ${labelOf(id)}`;
        });
      }
      if (read.length > 0) continue;
      const search = tool === "entity_search" && isObj(result) ? result : null;
      if (typeof search?.schema_id === "string" && typeof search.total === "number") {
        say(`Searched ${labelOf(search.schema_id)}, ${search.total} found`);
      } else say(COPY.get(tool)?.done ?? humanize(tool));
    }
  }
  if (failed > 0) say(`${failed} failed`);
  if (stopped > 0) say(`${stopped} stopped`);
  if (unconfirmed > 0) say(`${unconfirmed} unconfirmed`);
  return [...phrases.values()].map((phrase) => phrase()).join(" · ");
}
