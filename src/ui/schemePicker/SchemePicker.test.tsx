// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { SchemePicker } from "./SchemePicker";
beforeEach(() => {
  vi.stubGlobal("localStorage", window.sessionStorage);
});
afterEach(() => {
  cleanup();
  window.sessionStorage.clear();
  vi.unstubAllGlobals();
});

it("names the active scheme and saves or clears an override only for its project", () => {
  const onChange = vi.fn();
  const view = (id: string) => (
    <SchemePicker projectId={id} automatic="pine" onSchemeChange={onChange} />
  );
  const { rerender } = render(view("a"));
  const choice = (name: string) => screen.getByRole("button", { name });
  expect(screen.getAllByRole("button").map((b) => b.textContent)).toEqual([
    "Automatic (Pine)✓",
    "Lagoon",
    "Cobalt",
    "Aurora",
    "Violet",
    "Plum",
    "Amber",
    "Pine",
    "Smoke",
  ]);
  fireEvent.click(choice("Amber"));
  expect(choice("Amber").getAttribute("aria-pressed")).toBe("true");
  expect(onChange).toHaveBeenLastCalledWith("amber");
  rerender(view("b"));
  expect(screen.getByRole("button", { name: /Automatic.*Pine/, pressed: true })).toBeDefined();
  rerender(view("a"));
  expect(choice("Amber").getAttribute("aria-pressed")).toBe("true");
  fireEvent.click(choice("Automatic (Pine)"));
  expect(onChange).toHaveBeenLastCalledWith("pine");
  rerender(view("b"));
  rerender(view("a"));
  expect(choice("Automatic (Pine)").getAttribute("aria-pressed")).toBe("true");
});

it("ignores bad data and reports unsaved changes when storage fails", () => {
  vi.stubGlobal("localStorage", {
    getItem: () => "red",
    setItem: () => {
      throw new Error("quota");
    },
  });
  render(<SchemePicker projectId="b" automatic="pine" />);
  expect(screen.getByRole("button", { name: /Automatic.*Pine/, pressed: true })).toBeDefined();
  fireEvent.click(screen.getByRole("button", { name: "Smoke" }));
  expect(screen.getByRole("status").textContent).toMatch(/couldn’t save/i);
});

it("publishes the effective scheme on restore and follows automatic changes until overridden", () => {
  const received: string[] = [];
  const view = (projectId: string, automatic: "pine" | "violet") => (
    <SchemePicker
      projectId={projectId}
      automatic={automatic}
      onSchemeChange={(id) => received.push(`${projectId}:${id}`)}
    />
  );
  const { rerender } = render(view("a", "pine"));
  expect(received).toEqual(["a:pine"]);
  rerender(view("a", "pine"));
  rerender(view("a", "violet"));
  fireEvent.click(screen.getByRole("button", { name: "Amber" }));
  rerender(view("a", "pine"));
  rerender(view("b", "pine"));
  rerender(view("a", "pine"));
  fireEvent.click(screen.getByRole("button", { name: "Automatic (Pine)" }));
  expect(received).toEqual(["a:pine", "a:violet", "a:amber", "b:pine", "a:amber", "a:pine"]);
});
