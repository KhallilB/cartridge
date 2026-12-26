// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { ToolItem } from "../chat/toolSummary";
import type { StudioClient } from "../ipc/client";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";
import { LookedAt } from "./LookedAt";

afterEach(cleanup);

/** Answers for any project and version, and says which it was asked for. */
function studio() {
  const asked: string[] = [];
  const { client } = createFakeStudio();
  const invokeCommand: StudioClient["invokeCommand"] = async (name, params) => {
    const { project_id, rev } = params as { project_id: string; rev: number };
    asked.push(`${project_id} ${rev}`);
    const known = { ...params, project_id: FAKE_PROJECT_ID, rev: 0 };
    return { ...((await client.invokeCommand(name, known)) as object), project_id, rev };
  };
  return { asked, client: { ...client, invokeCommand } };
}
const result = { record: { schema_id: "people", id: "lower:2" } };
const read = { kind: "tool", tool: "entity_get", status: "completed", result };
const group = { tools: [read as unknown as ToolItem], isGrowing: false, onOpen: () => {} };
const settle = () => new Promise((done) => setTimeout(done, 20));

describe("What the agent looked at", () => {
  it("asks again for a new group in another version or project, but not for one that is there", async () => {
    const { asked, client } = studio();
    const show = (key: string, projectId: string, headRev: number) => (
      <LookedAt key={key} {...group} client={client} projectId={projectId} headRev={headRev} />
    );
    const { rerender } = render(show("a", "p1", 1));
    await screen.findByRole("button", { name: /^Looked at Keeper/ });
    rerender(show("a", "p1", 2));
    await settle();
    expect(asked).toEqual(["p1 1"]);
    rerender(show("b", "p1", 2));
    await screen.findByRole("button", { name: /^Looked at Keeper/ });
    rerender(show("c", "p2", 2));
    await screen.findByRole("button", { name: /^Looked at Keeper/ });
    rerender(show("d", "p2", 2));
    await screen.findByRole("button", { name: /^Looked at Keeper/ });
    expect(asked).toEqual(["p1 1", "p1 2", "p2 2"]);
  });
});
