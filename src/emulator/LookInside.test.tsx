// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { ProjectSnapshot, ProposalSummary } from "../ipc/types";
import { LookInside } from "./LookInside";

afterEach(cleanup);

const project = {
  project: { id: "p", title: "Lantern Keep", head_rev: 8 },
  header: { title: "LANTERN", rom_size: 8192 },
} as unknown as ProjectSnapshot;

it("offers the newest version while an older one runs, and opens what a version changed", () => {
  const onReload = vi.fn();
  const onCompareWith = vi.fn();
  render(
    <LookInside
      open
      project={project}
      proposals={[]}
      loadedRev={6}
      onClose={() => {}}
      onSchemeChange={() => {}}
      onReviewSuggestions={() => {}}
      onReload={onReload}
      onCompareWith={onCompareWith}
      onShowOriginal={() => {}}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Load v8" }));
  expect(onReload).toHaveBeenCalledTimes(1);
  // Six versions are listed; the rest are counted.
  expect(screen.getByText("and 2 older")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "See what changed in v7" }));
  expect(onCompareWith).toHaveBeenCalledWith(7);
});

const suggestion = (id: string, overrides: Partial<ProposalSummary> = {}): ProposalSummary => ({
  id,
  project_id: "p",
  request_id: `req-${id}`,
  expected_revision: 8,
  patch_json: JSON.stringify({ kind: "revert_to_revision", target_revision: 7 }),
  status: "pending",
  reject_reason: null,
  expires_at: 0,
  created_at: 1,
  ...overrides,
});

const lookInside = (proposals: readonly ProposalSummary[]) => (
  <LookInside
    open
    project={project}
    proposals={proposals}
    loadedRev={8}
    onClose={() => {}}
    onSchemeChange={() => {}}
    onReviewSuggestions={() => {}}
    onCompareWith={() => {}}
    onShowOriginal={() => {}}
  />
);

it("counts only suggestions that can still be approved", () => {
  const tooLate = [
    suggestion("older", { expected_revision: 7 }),
    suggestion("expired", { expires_at: 1 }),
  ];
  const { rerender } = render(lookInside([suggestion("open"), ...tooLate]));
  expect(screen.getByRole("button", { name: "Review 1 suggestion" })).toBeTruthy();
  rerender(lookInside(tooLate));
  expect(screen.queryByRole("button", { name: /^Review/ })).toBeNull();
});
