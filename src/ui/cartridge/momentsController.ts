import type { ProposalSummary, StudioEvent } from "../../ipc/types";
import { SPRINGS, type SpringName, type SpringState, stepSpring } from "../springs";

type Moment = "Open" | "Offer" | "Take in" | "Seat" | "Look inside";

const rest: SpringState = { value: 0, velocity: 0, settled: true };

function prefersReducedMotion() {
  return typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
}

// Scope one controller to a project stream. The renderer advances it until done.
export function createMomentsController(
  projectId: string,
  announce: (message: string) => void,
  reducedMotion = prefersReducedMotion,
) {
  let lastSeq = -1;
  let seated = false;
  const pending = new Set<string>();
  let inside = false;
  let moment: Moment | null = null;
  let spring: SpringName = "settle";
  let landNext = false;
  let target = 0;
  let state = rest;

  function start(next: Moment, first: SpringName, message: string, end = 1) {
    if (next === moment && target === end && !state.settled) {
      announce(message);
      return;
    }
    // Reverse the same physical part in place. Unrelated motion yields to the new target.
    const reversing = next === moment && target !== end;
    state = reversing ? state : { ...rest, value: 1 - end };
    target = end;
    moment = next;
    spring = first;
    landNext = next === "Open" || next === "Take in";
    state = { ...state, settled: state.value === target && state.velocity === 0 };
    announce(message);
  }

  function lookInside(open: boolean) {
    if (inside === open) return;
    inside = open;
    if (open) start("Look inside", "settle", "Looking inside the cartridge.");
    else start("Look inside", "press", "Cartridge closed.", 0);
  }

  // Revision events also cover undo and carry no proposal ID. Refresh from the current project snapshot.
  function reconcileProposals(
    seq: number,
    proposals: readonly Pick<ProposalSummary, "id" | "project_id" | "status">[],
  ) {
    if (seq !== lastSeq) return;
    pending.clear();
    for (const proposal of proposals) {
      if (proposal.project_id === projectId && proposal.status === "pending")
        pending.add(proposal.id);
    }
  }

  function consume(event: StudioEvent) {
    if (event.project_id !== projectId || event.seq <= lastSeq) return;
    lastSeq = event.seq;
    switch (event.kind) {
      case "project.opened":
        seated = true;
        pending.clear();
        inside = false;
        start("Open", "settle", "Project opened.");
        break;
      case "proposal.created":
      case "proposal.rejected": {
        const { payload } = event;
        if (!payload || typeof payload !== "object" || !("id" in payload)) return;
        const { id } = payload;
        if (typeof id !== "string" || !id.trim()) return;
        if (event.kind === "proposal.created") {
          pending.add(id);
          start("Offer", "arrive", "New proposal ready for review.");
        } else if (pending.delete(id) && pending.size === 0) {
          start("Offer", "press", "Proposal rejected.", 0);
        } else {
          announce("Proposal rejected.");
        }
        break;
      }
      case "revision.committed":
        seated = false;
        start("Take in", "settle", "Revision saved. Reload to play it.");
        break;
      case "emu.reloaded":
        seated = true;
        start("Seat", "land", "Game loaded.");
        break;
      case "look-inside":
        lookInside(true);
        break;
    }
  }

  function advance(dtSeconds: number) {
    if (!state.settled) {
      const snap = reducedMotion();
      state = stepSpring(state, target, SPRINGS[spring], dtSeconds, snap);
      if (state.settled && landNext) {
        spring = "land";
        landNext = false;
        if (!snap) state = { ...rest, settled: false };
      }
    }
    return {
      moment,
      spring,
      seated,
      offered: pending.size > 0,
      inside,
      target,
      value: state.value,
      velocity: state.velocity,
      done: state.settled,
    };
  }

  return { consume, reconcileProposals, lookInside, advance };
}
