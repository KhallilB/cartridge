// @vitest-environment jsdom
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { ChatProposalCard } from "../chat/ChatProposalCard";
import { SelectedRecord } from "../inspector/SelectedRecord";
import { PREVIEW_PROJECT_ID, createPreviewStudioClient } from "../ipc/client";
import { parseProjectSnapshot, parseProposalList } from "../ipc/contracts";
import { GUILD_ITEMS, GUILD_SCHEMAS } from "../ipc/madeUpGuild";
import { HARBOUR_ITEMS, HARBOUR_SCHEMAS } from "../ipc/madeUpHarbour";
import type { ProposalSummary } from "../ipc/types";
import { stubDrawing } from "../testing/fakePictures";

beforeEach(stubDrawing);
afterEach(cleanup);

const CLIENTS = {
  harbour: createPreviewStudioClient("harbour"),
  guild: createPreviewStudioClient("guild"),
};
/** Each made-up kind, with what the record list calls its record. */
const SCHEMAS = [...HARBOUR_SCHEMAS, ...GUILD_SCHEMAS];
const ITEMS = { ...HARBOUR_ITEMS, ...GUILD_ITEMS };
const KINDS = SCHEMAS.map((schema) => {
  const item = ITEMS[schema.id]?.[0] ?? { id: "", label: "" };
  const game = HARBOUR_SCHEMAS.includes(schema) ? ("harbour" as const) : ("guild" as const);
  return { kind: schema.label, schema, client: CLIENTS[game], ...item };
});

async function suggestionFor(id: string, client = CLIENTS.harbour): Promise<ProposalSummary> {
  const raw = await client.invokeCommand("proposal_list", { project_id: PREVIEW_PROJECT_ID });
  const parsed = parseProposalList(raw);
  const found = parsed.ok && parsed.value.find(({ patch_json }) => patch_json.includes(`"${id}"`));
  if (!found) throw new Error(`no suggestion for ${id}`);
  return found;
}

const showInChat = (proposal: ProposalSummary, client = CLIENTS.harbour) =>
  render(
    <ChatProposalCard
      client={client}
      projectId={PREVIEW_PROJECT_ID}
      headRev={0}
      romSize={undefined}
      proposal={proposal}
      schemas={SCHEMAS}
    />,
  );

/** Every part of the result that would draw as a gap. */
const gaps = () =>
  [...document.querySelectorAll(".crt-result-part")].filter(
    (part) => !part.textContent?.trim() && !part.querySelector("canvas"),
  );

describe("records that aren't built like a patrol", () => {
  it.each(KINDS)(
    "opens $kind in Records under its listed name",
    async ({ schema, client, id, label }) => {
      const raw = await client.invokeCommand("project_get", { project_id: PREVIEW_PROJECT_ID });
      const project = parseProjectSnapshot(raw);
      if (!project.ok) throw new Error(project.error);
      render(
        <SelectedRecord
          ready={{
            status: "ready",
            project: project.value,
            profileId: "made-up",
            schemas: SCHEMAS,
            proposals: [],
            resyncing: false,
          }}
          schema={schema}
          entityId={id}
          client={client}
          onReload={async () => {}}
          onBeforeCommit={(run) => run()}
          onNotify={() => {}}
          onUnsavedChange={() => {}}
          agentFocus={null}
          followAgent={false}
          title={null}
        />,
      );
      expect(await screen.findByRole("heading", { level: 3, name: label })).toBeTruthy();
      expect(gaps()).toEqual([]);
      expect(document.querySelectorAll(".crt-value-row")).toHaveLength(schema.fields.length);
    },
  );

  it.each(KINDS)("names $kind on a chat card as the list does", async ({ client, id, label }) => {
    showInChat(await suggestionFor(id, client), client);
    expect(await screen.findByText(/^\d+ changes?, nothing saved yet$/)).toBeTruthy();
    expect(document.querySelector(".crt-proposal-title")?.textContent).toBe(label);
    expect(gaps()).toEqual([]);
  });

  it("names a suggestion that was turned down as the list does", async () => {
    showInChat({ ...(await suggestionFor("door-0")), status: "rejected" });
    expect(await screen.findByText(/Suggestion for Cellar door/)).toBeTruthy();
  });

  it("shows a stat on a chat card as one line, with its name said once", async () => {
    showInChat(await suggestionFor("person-0", CLIENTS.guild), CLIENTS.guild);
    const result = within(await screen.findByRole("region", { name: "Result" }));
    const pace = result.getByText(/^Pace/).closest("li");
    expect(pace?.textContent).toMatch(/^Pace 35 → to -13/);
    expect(result.getAllByText(/^Pace/)).toHaveLength(1);
  });

  it("calls a choice the same in the result and in its row", async () => {
    showInChat(await suggestionFor("person-0", CLIENTS.guild), CLIENTS.guild);
    const result = within(await screen.findByRole("region", { name: "Result" }));
    const trade = result.getByText(/^Trade/).closest("li");
    expect(trade?.textContent).toBe("Trade Courier (0) → to Mason");
    const row = await screen.findByRole("combobox", { name: "Trade" });
    expect(row.textContent).toBe("Mason");
    expect(screen.getByRole("button", { name: "Put trade back to Courier (0)" })).toBeTruthy();
  });

  it("says On and Off for a switch", async () => {
    showInChat(await suggestionFor("door-0"));
    const old = await screen.findByRole("button", { name: "Put locked back to Off" });
    expect(within(old).getByText("Off", { exact: false })).toBeTruthy();
  });
});
