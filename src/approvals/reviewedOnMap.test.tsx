// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { ProposalSummary } from "../ipc/types";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";
import { ProposalCard } from "./ProposalCard";
import { createAdjustmentStore } from "./adjustments";
import { ReviewedOnMap } from "./reviewedOnMap";

afterEach(cleanup);

it("lets a folded card decide nothing, also when a question is answered late", async () => {
  const { client } = createFakeStudio();
  const project_id = FAKE_PROJECT_ID;
  const fields = { level: { kind: "u8", value: 30 } };
  const target = { project_id, schema_id: "enemies", entity_id: "0", expected_revision: 0 };
  await client.invokeCommand("entity_propose", { ...target, fields });
  const [proposal] = (await client.invokeCommand("proposal_list", { project_id })) as [
    ProposalSummary,
  ];
  const { schemas } = (await client.invokeCommand("entity_schemas", { project_id })) as {
    schemas: never;
  };
  const adjustments = createAdjustmentStore();
  const decide = vi.spyOn(adjustments, "decide");
  let answer = () => {};
  const view = (reviewed: string | null) => (
    <ReviewedOnMap.Provider value={reviewed}>
      <ProposalCard
        {...{ client, proposal, schemas, adjustments }}
        projectId={project_id}
        headRev={0}
        onBeforeApprove={(run) => {
          answer = run;
        }}
      />
    </ReviewedOnMap.Provider>
  );
  const { rerender } = render(view(null));
  const button = (name: string) =>
    screen.getByRole<HTMLButtonElement>("button", { name, hidden: true });
  await waitFor(() => expect(button("Approve").disabled).toBe(false));
  fireEvent.click(button("Approve"));
  rerender(view(proposal.id));
  expect([button("Approve").disabled, button("Reject").disabled]).toEqual([true, true]);
  answer();
  expect(decide).not.toHaveBeenCalled();
  rerender(view(null));
  answer();
  expect(decide).toHaveBeenCalledTimes(1);
});
