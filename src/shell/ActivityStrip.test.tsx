// @vitest-environment jsdom
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { OLDER_APPROVED } from "../approvals/model";
import {
  APPROVED_WITH_EDITS,
  commitStaged,
  newRequestId,
  restoreCheckpoint,
  restoreRevision,
} from "../approvals/versionActions";
import type { StudioClient } from "../ipc/client";
import { createStudioStore } from "../state/studioStore";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";
import { ActivityStrip } from "./ActivityStrip";

afterEach(cleanup);

const level = (value: number) => ({ level: { kind: "u8", value } });

async function openActivity() {
  const { client } = createFakeStudio();
  const store = createStudioStore(client);
  await store.connect(FAKE_PROJECT_ID);
  const suggest = async (request_id: string, expected_revision: number, fields: object) => {
    const staged = await client.invokeCommand("entity_propose", {
      project_id: FAKE_PROJECT_ID,
      request_id,
      expected_revision,
      schema_id: "enemies",
      entity_id: "2",
      fields,
    });
    return (staged as { id: string }).id;
  };
  /** Each row without its number, newest first. */
  const rows = async (expected: readonly string[]) => {
    await act(() => store.refresh());
    render(<ActivityStrip client={client} state={store.getSnapshot()} />);
    await waitFor(() =>
      expect(
        screen.getAllByRole("listitem").map((row) => row.textContent?.replace(/^#\d+/, "")),
      ).toEqual(expected),
    );
    cleanup();
  };
  return { client, store, suggest, rows };
}

const reject = (client: StudioClient, proposal_id: string, reason: string) =>
  client.invokeCommand("changes_reject", { project_id: FAKE_PROJECT_ID, proposal_id, reason });

it("says what a suggestion changes and what became of it, never an internal ID", async () => {
  const { client, suggest, rows } = await openActivity();
  const first = await suggest("agent-1", 0, level(12));
  await rows(["SuggestionClay Knight: Level"]);
  await commitStaged(client, FAKE_PROJECT_ID, first);
  const second = await suggest("agent-2", 1, { ...level(13), hp: { kind: "u16", value: 9 } });
  await reject(client, second, "Rejected by user");
  await rows([
    "RejectedClay Knight: Level, Hit points",
    "SuggestionClay Knight: Level, Hit points",
    "Approved, saved as v1Clay Knight: Level",
    "SuggestionClay Knight: Level",
  ]);
});

it("doesn't call a replaced suggestion rejected, as nobody turned it down", async () => {
  const { client, suggest, rows } = await openActivity();
  const first = await suggest("agent-1", 0, level(12));
  const second = await suggest("agent-2", 0, level(13));
  await reject(client, first, `replaced_by:${second}`);
  await rows([
    "ReplacedClay Knight: Level",
    "SuggestionClay Knight: Level",
    "SuggestionClay Knight: Level",
  ]);
});

it("names a replacement by the same rule as the chat card", async () => {
  const { client, suggest, rows } = await openActivity();
  const own = await suggest(newRequestId("edit"), 0, level(12));
  const unknown = await suggest("agent-1", 0, level(13));
  const newer = await suggest("agent-2", 0, level(14));
  await reject(client, own, `replaced_by:${newer}`);
  await reject(client, unknown, "replaced_by:nobody");
  await rows([
    "RejectedClay Knight: Level",
    "ReplacedClay Knight: Level",
    "SuggestionClay Knight: Level",
    "SuggestionClay Knight: Level",
  ]);
});

it("calls a person's own edits saved, and a suggestion they edited approved with their edits", async () => {
  const { client, suggest, rows } = await openActivity();
  const original = await suggest("agent-1", 0, level(12));
  const own = await suggest(newRequestId("edit"), 0, level(20));
  await commitStaged(client, FAKE_PROJECT_ID, own);
  await reject(client, original, APPROVED_WITH_EDITS);
  await rows([
    "Approved with your editsClay Knight: Level",
    "Saved as v1Clay Knight: Level",
    "SuggestionClay Knight: Level",
  ]);
});

it("says a newer suggestion wasn't used when the person kept the older one", async () => {
  const { client, suggest, rows } = await openActivity();
  const older = await suggest("agent-1", 0, level(12));
  const newer = await suggest("agent-2", 0, level(13));
  await reject(client, older, `replaced_by:${newer}`);
  await reject(client, newer, `${OLDER_APPROVED}${older}`);
  await rows([
    "Not usedClay Knight: Level",
    "ReplacedClay Knight: Level",
    "SuggestionClay Knight: Level",
    "SuggestionClay Knight: Level",
  ]);
});

it("says a person's own edit wasn't saved when it failed", async () => {
  const { client, suggest, rows } = await openActivity();
  const own = await suggest(newRequestId("edit"), 0, level(20));
  await commitStaged(client, FAKE_PROJECT_ID, await suggest("agent-1", 0, level(12)));
  await commitStaged(client, FAKE_PROJECT_ID, own).catch(() => {});
  await rows([
    "Not savedClay Knight: Level",
    "Approved, saved as v1Clay Knight: Level",
    "SuggestionClay Knight: Level",
  ]);
});

it("says which version or checkpoint was brought back", async () => {
  const { client, suggest, rows } = await openActivity();
  await commitStaged(client, FAKE_PROJECT_ID, await suggest(newRequestId("edit"), 0, level(20)));
  await client.invokeCommand("checkpoint_pin", {
    project_id: FAKE_PROJECT_ID,
    rev: 1,
    label: "Before the boss",
  });
  await restoreRevision(client, FAKE_PROJECT_ID, 0, 1);
  await restoreCheckpoint(client, FAKE_PROJECT_ID, "chk-1", 2);
  await rows([
    'Saved as v3Restores the checkpoint "Before the boss" as a new version',
    "Saved as v2Restores the original game as a new version",
    "CheckpointBefore the boss · v1",
    "Saved as v1Clay Knight: Level",
  ]);
});
