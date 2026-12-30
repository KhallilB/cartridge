// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useUnsavedEdits } from "./useUnsavedEdits";

afterEach(cleanup);

function guard() {
  const { result } = renderHook(() => useUnsavedEdits(() => []));
  return {
    edits: result.current.guards,
    lost: () => (result.current.question.open ? result.current.question.lost : null),
    discard: () => act(() => result.current.question.onDiscard()),
  };
}

it("asks before the project closes, but not before a new version, about changes on the map", () => {
  const { edits, lost, discard } = guard();
  edits.map.onUnsavedChange("draft", true);
  const [save, close] = [vi.fn(), vi.fn()];
  act(() => edits.chat.onBeforeCommit(save));
  expect(save).toHaveBeenCalledOnce();
  expect(lost()).toBeNull();
  act(() => edits.leaveProject(close));
  expect(close).not.toHaveBeenCalled();
  expect(lost()).toMatchObject({ map: true, record: false, leaving: true });
  discard();
  expect(close).toHaveBeenCalledOnce();
});

it("asks about half-typed text in a review before a new version, unless that saves it", () => {
  const { edits, lost } = guard();
  edits.map.onUnsavedChange("p1", true, "EMBER");
  const [own, other] = [vi.fn(), vi.fn()];
  act(() => edits.map.onBeforeCommit(own, "p1"));
  expect([own.mock.calls.length, lost()]).toEqual([1, null]);
  act(() => edits.chat.onBeforeCommit(other, "p2"));
  expect(other).not.toHaveBeenCalled();
  expect(lost()).toMatchObject({ map: false, suggestions: ["EMBER"], leaving: false });
});

it("asks once, also when leaving leads on to something that would ask again", () => {
  const { edits, lost, discard } = guard();
  edits.map.onUnsavedChange("draft", true);
  edits.record.onUnsavedChange("draft", true);
  const show = vi.fn();
  act(() => edits.openRecord(() => edits.map.onLeave(show)));
  expect(lost()).toMatchObject({ map: true, record: true });
  discard();
  expect(show).toHaveBeenCalledOnce();
  expect(lost()).toBeNull();
});

it("still knows the changes after a no, and after a save that was let through", () => {
  const { edits, lost, discard } = guard();
  edits.record.onUnsavedChange("draft", true);
  act(() => edits.chat.onBeforeCommit(vi.fn()));
  discard();
  // The save can still fail, and then they are all still there.
  act(() => edits.leaveRecord(vi.fn()));
  expect(lost()).toMatchObject({ record: true, leaving: true });
});

it("keeps a choice that waits for a save when something else is only saved", () => {
  const { edits, lost } = guard();
  edits.map.onUnsavedChange("draft", true);
  edits.map.onSaving(true);
  const [first, second] = [vi.fn(), vi.fn()];
  act(() => edits.map.onLeave(first));
  act(() => edits.chat.onBeforeCommit(vi.fn()));
  edits.map.onUnsavedChange("draft", false);
  act(() => edits.map.onSaving(false));
  expect(first).toHaveBeenCalledOnce();
  // A question about a later choice takes its place as well.
  edits.map.onUnsavedChange("draft", true);
  edits.map.onSaving(true);
  act(() => edits.map.onLeave(first));
  edits.map.onUnsavedChange("draft", false);
  edits.record.onUnsavedChange("draft", true);
  act(() => edits.leaveRecord(second));
  expect(lost()).toMatchObject({ record: true });
  act(() => edits.map.onSaving(false));
  expect(first).toHaveBeenCalledOnce();
});

it("excludes stashed return-stack edits from commit prompts while guarding leave and child back", () => {
  const { edits, lost, discard } = guard();
  edits.record.onUnsavedChange("stashed", true);

  // Saving the jumped-to child record does not falsely warn about stashed parent edits.
  const saveChild = vi.fn();
  act(() => edits.record.onBeforeCommit(saveChild, "draft"));
  expect(saveChild).toHaveBeenCalledOnce();
  expect(lost()).toBeNull();

  // Returning from a clean child record does not warn about the parent's stashed edits.
  const backClean = vi.fn();
  act(() => edits.leaveCurrentRecord(backClean));
  expect(backClean).toHaveBeenCalledOnce();
  expect(lost()).toBeNull();

  // Returning from a dirty child record asks before discarding the child's edits.
  edits.record.onUnsavedChange("draft", true);
  const backDirty = vi.fn();
  act(() => edits.leaveCurrentRecord(backDirty));
  expect(backDirty).not.toHaveBeenCalled();
  expect(lost()).toMatchObject({ record: true, leaving: true });
  discard();
  expect(backDirty).toHaveBeenCalledOnce();

  // Leaving the record pane altogether still guards the stashed parent edits.
  const leaveAll = vi.fn();
  act(() => edits.openRecord(leaveAll));
  expect(leaveAll).not.toHaveBeenCalled();
  expect(lost()).toMatchObject({ record: true, leaving: true });
});

it("asks before what can move ids while the map has changes, and never for the map's own save", () => {
  const next = vi.fn((_: { suggestion?: string; version?: number }) => "MARA" as string | null);
  const { result } = renderHook(() => useUnsavedEdits(() => [], undefined, next));
  const { guards } = result.current;
  const run = vi.fn();
  const asked = (go: () => void) => {
    act(go);
    const { open, lost, onKeep } = result.current.question;
    act(onKeep);
    return open ? lost?.moved : null;
  };
  expect(asked(() => guards.chat.onBeforeCommit(run, "p1"))).toBeNull();
  guards.map.onUnsavedChange("typed", true);
  expect(asked(() => guards.map.onBeforeCommit(run))).toBeNull();
  expect(next).not.toHaveBeenCalled();
  for (const place of ["chat", "record", "map"] as const)
    expect(asked(() => guards[place].onBeforeCommit(run, "p1"))).toBe("MARA");
  expect(next).toHaveBeenLastCalledWith({ suggestion: "p1" });
  expect(asked(() => guards.chat.onBeforeRestore(run, 4))).toBe("MARA");
  expect(next).toHaveBeenLastCalledWith({ version: 4 });
  expect(asked(() => guards.chat.onBeforeRestore(run))).toBe("MARA");
  next.mockReturnValue(null);
  expect(asked(() => guards.chat.onBeforeCommit(run, "p1"))).toBeNull();
});
