// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { ProjectSnapshot } from "../ipc/types";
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
