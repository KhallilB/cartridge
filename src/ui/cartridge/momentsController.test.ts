// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioEvent } from "../../ipc/types";
import { createMomentsController } from "./index";

function event(kind: string, seq = 1, project_id = "demo"): StudioEvent {
  return {
    kind,
    seq,
    project_id,
    payload: kind.startsWith("proposal.") ? { id: "A" } : {},
    timestamp_ms: 1,
  };
}

function setup() {
  const words: string[] = [];
  const controller = createMomentsController("demo", (text) => words.push(text));
  return { controller, words };
}

afterEach(() => {
  vi.unstubAllGlobals();
  window.sessionStorage.clear();
  delete document.documentElement.dataset.motion;
});

describe("Cartridge moments", () => {
  it.each([
    ["project.opened", "Open", ["settle", "land"], /opened/i],
    ["proposal.created", "Offer", ["arrive"], /suggestion/i],
    ["revision.committed", "Take in", ["settle", "land"], /saved/i],
    ["emu.reloaded", "Seat", ["land"], /loaded/i],
    ["look-inside", "Look inside", ["settle"], /opened/i],
  ] as const)("plays %s one phase at a time", (kind, moment, phases, message) => {
    const { controller, words } = setup();
    controller.consume(event(kind));
    expect(words[0]).toMatch(message);
    const seen = new Set<string>();
    let frame = controller.advance(0);
    for (let i = 0; i < 120 && !frame.done; i++) {
      expect(frame.moment).toBe(moment);
      seen.add(frame.spring);
      frame = controller.advance(1 / 60);
    }
    expect([...seen]).toEqual(phases);
    expect(frame).toMatchObject({ done: true, value: 1, velocity: 0 });
    expect(words).toHaveLength(1);
  });

  it("keeps every announcement but moves only to the latest saved state", () => {
    const { controller, words } = setup();
    controller.consume(event("proposal.created"));
    controller.consume(event("revision.committed", 2));
    controller.reconcileProposals(2, []);
    controller.consume(event("emu.reloaded", 3));
    controller.consume(event("proposal.created", 2));
    controller.consume(event("project.opened", 4, "other"));
    controller.consume(event("agent.focus", 5));
    expect(words).toHaveLength(3);
    expect(controller.advance(0.016)).toMatchObject({
      moment: "Seat",
      seated: true,
      offered: false,
    });
    expect(controller.advance(0.016).value).toBeGreaterThan(0);
  });

  it("keeps the sheet open until the last pending proposal is rejected", () => {
    const { controller, words } = setup();
    controller.consume(event("proposal.created"));
    controller.consume({ ...event("proposal.created", 2), payload: { id: "B" } });
    const slide = controller.advance(0.04);
    controller.consume(event("proposal.rejected", 3));
    expect(controller.advance(0)).toEqual(slide);
    expect(words[2]).toMatch(/rejected/i);
    controller.consume({ ...event("proposal.rejected", 4), payload: {} });
    expect(controller.advance(0).offered).toBe(true);
    controller.consume({ ...event("proposal.rejected", 5), payload: { id: "B" } });
    expect(controller.advance(0)).toMatchObject({ offered: false, target: 0 });
  });

  it("keeps offers across a revision until a current proposal snapshot resolves them", () => {
    const { controller } = setup();
    controller.consume(event("proposal.created"));
    controller.consume({ ...event("proposal.created", 2), payload: { id: "B" } });
    controller.consume({ ...event("revision.committed", 3), payload: { rev: 2 } });
    expect(controller.advance(0)).toMatchObject({ offered: true, moment: "Take in" });
    controller.reconcileProposals(2, []);
    expect(controller.advance(0).offered).toBe(true);
    controller.reconcileProposals(3, [
      { id: "A", project_id: "demo", status: "committed" },
      { id: "B", project_id: "demo", status: "pending" },
      { id: "C", project_id: "other", status: "pending" },
    ]);
    expect(controller.advance(0).offered).toBe(true);
    controller.consume({ ...event("proposal.rejected", 4), payload: { id: "B" } });
    expect(controller.advance(0).offered).toBe(false);
  });

  it("coalesces another offer during arrival without rewinding it", () => {
    const { controller, words } = setup();
    controller.consume(event("proposal.created"));
    const slide = controller.advance(0.04);
    controller.consume(event("proposal.created", 2));
    expect(controller.advance(0)).toEqual(slide);
    expect(words).toHaveLength(2);
  });

  it("preserves speed when the user closes the project view mid-flight", () => {
    const { controller, words } = setup();
    controller.lookInside(true);
    const opening = controller.advance(0.05);
    expect(opening.velocity).toBeGreaterThan(0);
    controller.lookInside(false);
    expect(controller.advance(0)).toMatchObject({
      value: opening.value,
      velocity: opening.velocity,
      spring: "press",
    });
    expect(controller.advance(0.1).velocity).toBeLessThan(0);
    expect(words).toHaveLength(2);
  });

  it("withdraws a rejected offer without restarting the slide", () => {
    const { controller, words } = setup();
    controller.consume(event("proposal.created"));
    const slide = controller.advance(0.04);
    controller.consume(event("proposal.rejected", 2));
    expect(controller.advance(0)).toMatchObject({
      value: slide.value,
      velocity: slide.velocity,
      offered: false,
    });
    expect(words[1]).toMatch(/rejected/i);
  });

  it("snaps through all phases when motion is reduced, including during a frame", () => {
    let reduce = false;
    vi.stubGlobal("matchMedia", () => ({ matches: reduce }));
    const { controller, words } = setup();
    controller.consume(event("project.opened"));
    expect(controller.advance(0.05).done).toBe(false);
    reduce = true;
    expect(controller.advance(0)).toMatchObject({ done: true, seated: true, value: 1 });
    controller.consume(event("revision.committed", 2));
    expect(controller.advance(0)).toMatchObject({ done: true, seated: false, value: 1 });
    expect(words).toHaveLength(2);
  });

  it("snaps when the app's own switch turns motion off", () => {
    const { controller } = setup();
    controller.consume(event("project.opened"));
    expect(controller.advance(0.05).done).toBe(false);
    vi.stubGlobal("localStorage", window.sessionStorage);
    localStorage.setItem("cartridge.ui.motion", "reduced");
    document.documentElement.dataset.motion = "reduced";
    expect(controller.advance(0)).toMatchObject({ done: true, value: 1 });
  });
});
