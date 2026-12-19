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
  it("renders CoreSample ridges and revision rows with Compare and forward-only Undo", async () => {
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

    expect(screen.getByRole("group", { name: /Core sample/i })).toBeTruthy();
    expect(screen.getByText("r3 · current")).toBeTruthy();
    expect(screen.getByText("r0 · original")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Compare r1" }));
    expect(onCompareRevision).toHaveBeenCalledWith(1);

    fireEvent.click(screen.getByRole("button", { name: "Undo to r1" }));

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
      expect.objectContaining({ description: "Back to r1, saved as r4" }),
    );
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

    expect(screen.getByText(/r0 is the original game/i)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Undo to/i })).toBeNull();
  });
});
