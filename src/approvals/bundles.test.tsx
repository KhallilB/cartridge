// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import runtimeMade from "../../fixtures/shared/bundle-suggestion.json";
import { ChatProposalCard } from "../chat/ChatProposalCard";
import type { StudioClient } from "../ipc/client";
import { parseProposalList } from "../ipc/contracts";
import type { ProposalSummary } from "../ipc/types";
import { ProposalReviewBar } from "./ProposalReviewBar";
import { VersionLine } from "./VersionLine";
import { bundleWords, evaluateProposal, parseProposalPayload, whatChangesIn } from "./model";
import { useVersionNames } from "./useVersionNames";

afterEach(cleanup);

/** What `authoring.rs` stores: its summary in `what_changes`, and no `parts`, `edits` or ids. */
const stored = (summary: string) =>
  JSON.stringify({
    kind: "byte_patches",
    patches: [{ offset: 4660, bytes: [7, 9] }],
    what_changes: summary,
  });
const LAMP = "New Lamps record: Pier, Room Cellar";
const bundle = (over: Partial<ProposalSummary> = {}): ProposalSummary => ({
  id: "prop-1",
  project_id: "p1",
  request_id: "edit-1-1",
  expected_revision: 3,
  patch_json: stored(`Authoring bundle (1 resource(s): ${LAMP})`),
  status: "pending",
  reject_reason: null,
  expires_at: 0,
  created_at: 0,
  ...over,
});
const fakeClient = (invokeCommand = vi.fn(async (): Promise<unknown> => ({ rev: 4 }))) => {
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand,
    subscribeStudioEvents: () => () => {},
  };
  return { client, invokeCommand };
};

describe("suggestions from authoring_reconcile", () => {
  it("can be approved, and are called by what each part was sent as", () => {
    expect(evaluateProposal(bundle(), 3).eligible).toBe(true);
    expect(whatChangesIn(parseProposalPayload(bundle().patch_json))).toBe(LAMP);
    const three = stored("Authoring bundle (3 resource(s): lamp, script, room)");
    expect(whatChangesIn(parseProposalPayload(three))).toBe("3 linked changes: lamp, script, room");
  });

  it("reads one as the runtime lists it, and can approve it", () => {
    const listed = parseProposalList([runtimeMade]);
    const [made] = listed.ok ? listed.value : [];
    if (!made) throw new Error("the app can't read it");
    const payload = parseProposalPayload(made.patch_json);
    expect(payload.ok && payload.value.kind).toBe("bundle");
    expect(whatChangesIn(payload)).toBe(
      "3 linked changes: Take Person 1 away, Move Person 2, Add a guard",
    );
    expect(evaluateProposal(made, made.expected_revision).eligible).toBe(true);
  });

  it("reads one that the runtime cut short", () => {
    const long = `Authoring bundle (1 resource(s): Change ${"Pier".padEnd(180, "x")})`;
    // `tidy` in `version_names.rs` keeps 199 characters.
    const cut = `${long.slice(0, 199)}…`;
    expect(bundleWords(cut)).toBe(cut.slice(cut.indexOf("Change")));
    expect(bundleWords("Authoring bundle (1 resource(s): Change Pier")).toBeNull();
  });

  it("doesn't take other words without parts for one", () => {
    const damaged = bundle({ patch_json: stored("You start with more lives.") });
    expect(evaluateProposal(damaged, 3)).toMatchObject({ eligible: false, reason: "invalid" });
  });

  it("shows the person's own in words, with its bytes closed, and approves it", async () => {
    const { client, invokeCommand } = fakeClient();
    const onCommitted = vi.fn();
    render(
      <ProposalReviewBar
        bundles
        focusOn="prop-1"
        projectId="p1"
        headRev={3}
        proposals={[bundle()]}
        client={client}
        onCommitted={onCommitted}
      />,
    );
    const card = screen.getByRole("article", { name: `Your suggestion: ${LAMP}` });
    expect(document.activeElement).toBe(card);
    expect(card.textContent).not.toMatch(/0x|4660|1234|bundle/i);
    // An id alone doesn't prove whose it is, so what it writes can always be looked at.
    const bytes = screen.getByRole("button", { name: "Show bytes" });
    expect(bytes.getAttribute("aria-expanded")).toBe("false");
    expect(invokeCommand).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Approve" }));
    await waitFor(() => expect(onCommitted).toHaveBeenCalledWith(4));
    expect(invokeCommand.mock.calls).toEqual([
      ["changes_commit", { project_id: "p1", proposal_id: "prop-1" }],
    ]);
  });

  it("keeps an agent's bytes behind a closed heading, as nothing else says what they are", () => {
    const { client } = fakeClient();
    const agents = bundle({ request_id: "req-1" });
    render(
      <ProposalReviewBar bundles projectId="p1" headRev={3} proposals={[agents]} client={client} />,
    );
    expect(screen.getByRole("button", { name: "Show bytes" })).toBeTruthy();
  });

  it("links to no bytes from the chat, and says plainly when one wasn't saved", () => {
    const { client } = fakeClient();
    const chat = (proposal: ProposalSummary) => (
      <ChatProposalCard
        client={client}
        projectId="p1"
        headRev={3}
        romSize={undefined}
        proposal={proposal}
        schemas={[]}
        links={{ openEntity: () => {}, openBytes: () => {}, openChanges: () => {} }}
      />
    );
    const { rerender } = render(chat(bundle()));
    expect(screen.queryByRole("button", { name: "View bytes" })).toBeNull();
    rerender(chat(bundle({ status: "rejected", reject_reason: "Rejected by user" })));
    expect(screen.getByText(`Not saved: ${LAMP}`)).toBeTruthy();
  });

  it.each([
    ["the person's own", false, `${LAMP} v1`],
    ["an agent's", true, `The agent says: ${LAMP} v1`],
  ])("calls a version saved from %s by the same words", async (_, name_by_agent, drawn) => {
    const name = `Authoring bundle (1 resource(s): ${LAMP})`;
    const { client } = fakeClient(vi.fn(async () => [{ rev: 1, name, name_by_agent }]));
    const Names = () => <VersionLine rev={1} names={useVersionNames(client, "p1", 1, true)} />;
    const { container } = render(<Names />);
    await waitFor(() => expect(container.textContent).toBe(drawn));
  });

  it("tells the person to make their own again once the game has moved on", () => {
    expect(evaluateProposal(bundle(), 4).label).toMatch(/Make it again$/);
    expect(evaluateProposal(bundle({ request_id: "req-1" }), 4).label).toMatch(/Ask the agent/);
  });
});
