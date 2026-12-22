// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { RevisionTimeline } from "./RevisionTimeline";

afterEach(cleanup);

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
        client={makeClient(invokeCommand)}
        onCompareRevision={onCompareRevision}
        onCommitted={onCommitted}
        onNotify={onNotify}
      />,
    );

    expect(screen.getByRole("group", { name: /Version history/i })).toBeTruthy();
    expect(screen.getByText("v3 · current")).toBeTruthy();
    expect(screen.getByText("Original")).toBeTruthy();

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
        client={makeClient()}
        onCompareRevision={vi.fn()}
      />,
    );

    expect(screen.getByText(/Original is the unmodified game/i)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Undo to/i })).toBeNull();
  });
});
