// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { placeInList, stubMotion, stubPlaces } from "../testing/fakeMotion";
import { RevisionTimeline } from "./RevisionTimeline";
import type { VersionNames } from "./useVersionNames";

afterEach(cleanup);

const named = (rev: number, name: string, byAgent = false) =>
  [rev, { rev, name, byAgent }] as const;
const NAMES: VersionNames = new Map([
  named(0, "The original game"),
  named(1, "Pier Ada: Level 12 to 21"),
  named(2, "The tide comes in sooner", true),
  named(3, "Back to version 1"),
]);

function makeClient(invokeCommand = vi.fn()): StudioClient {
  return {
    mode: "tauri",
    listCommands: vi.fn().mockResolvedValue([]),
    invokeCommand,
    subscribeStudioEvents: () => () => {},
  };
}

describe("RevisionTimeline", () => {
  it("renders CoreSample ridges and revision rows with Compare and forward-only Restore", async () => {
    const invokeCommand = vi.fn().mockImplementation(async (name: string) => {
      if (name === "changes_revert_propose") return { id: "prop-revert-1" };
      if (name === "changes_commit") return { rev: 4 };
      return {};
    });
    const onCompareRevision = vi.fn();
    const onCommitted = vi.fn();
    const onNotify = vi.fn();

    render(
      <RevisionTimeline
        projectId="proj-1"
        headRev={3}
        names={NAMES}
        client={makeClient(invokeCommand)}
        onCompareRevision={onCompareRevision}
        onCommitted={onCommitted}
        onNotify={onNotify}
      />,
    );

    expect(screen.getByRole("group", { name: /Version history/i })).toBeTruthy();
    expect(screen.getByText("v3 · current")).toBeTruthy();
    const rows = screen.getAllByRole("listitem").map((row) => row.querySelector("span"));
    expect(rows.map((row) => row?.textContent?.trim())).toEqual([
      "Back to version 1 v3 · current",
      "The agent says: The tide comes in sooner v2",
      "Pier Ada: Level 12 to 21 v1",
      "The original game",
    ]);

    fireEvent.click(screen.getByRole("button", { name: "Compare v1" }));
    expect(onCompareRevision).toHaveBeenCalledWith(1);

    fireEvent.click(screen.getByRole("button", { name: "Restore v1" }));

    await waitFor(() => {
      expect(invokeCommand).toHaveBeenCalledWith(
        "changes_revert_propose",
        expect.objectContaining({
          project_id: "proj-1",
          target_revision: 1,
          expected_revision: 3,
        }),
      );
      expect(invokeCommand).toHaveBeenCalledWith("changes_commit", {
        project_id: "proj-1",
        proposal_id: "prop-revert-1",
      });
    });

    expect(onCommitted).toHaveBeenCalledWith(4);
    expect(onNotify).toHaveBeenCalledWith(
      expect.objectContaining({ description: "v1 is now saved as v4." }),
    );
  });

  it("says why a restore failed, and lets it be tried again", async () => {
    const invokeCommand = vi.fn().mockImplementation(async (name: string) => {
      if (name === "changes_revert_propose") throw { code: "INTERNAL", message: "disk is full" };
      return {};
    });
    const onNotify = vi.fn();
    render(
      <RevisionTimeline
        projectId="proj-1"
        headRev={3}
        names={NAMES}
        client={makeClient(invokeCommand)}
        onCompareRevision={vi.fn()}
        onNotify={onNotify}
      />,
    );
    const restore = screen.getByRole("button", { name: "Restore v1" });
    fireEvent.click(restore);
    expect((await screen.findByRole("alert")).textContent).toContain("disk is full");
    await waitFor(() => expect(restore.hasAttribute("disabled")).toBe(false));
    expect(onNotify).not.toHaveBeenCalled();
  });

  it("shows original-game message when headRev is 0", () => {
    render(
      <RevisionTimeline
        projectId="proj-1"
        headRev={0}
        names={NAMES}
        client={makeClient()}
        onCompareRevision={vi.fn()}
      />,
    );

    expect(screen.getByText(/This is the original game/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Undo to/i })).toBeNull();
  });

  it("lists versions by number while they have no name", () => {
    render(
      <RevisionTimeline
        projectId="proj-1"
        headRev={1}
        names={new Map()}
        client={makeClient()}
        onCompareRevision={vi.fn()}
      />,
    );
    expect(screen.getByText("v1 · current")).toBeTruthy();
    expect(screen.getByText("Original")).toBeTruthy();
  });

  it("still makes room once the oldest version drops off the list", () => {
    const motion = stubMotion();
    stubPlaces(placeInList);
    const at = (headRev: number) => (
      <RevisionTimeline
        projectId="proj-1"
        headRev={headRev}
        names={NAMES}
        client={makeClient()}
        onCompareRevision={() => {}}
      />
    );
    const row = (text: RegExp) => screen.getByText(text).closest("li");
    const { rerender } = render(at(12));
    act(motion.layout);
    const oldest = row(/^v1$/);
    rerender(at(13));
    act(motion.layout);
    expect(motion.running(row(/^v12$/))[0]?.frames[0]?.translate).toBe("0px -30px");
    expect(motion.running(row(/^v13/))).toHaveLength(1);
    expect(oldest?.inert).toBe(true);
    motion.restore();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });
});
