// @vitest-environment jsdom
import { cleanup, createEvent, fireEvent, render, screen } from "@testing-library/react";
import { useRef, useState } from "react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { Composer, type Draft } from "./Composer";

const onSend = vi.fn();
beforeEach(() => onSend.mockReset());
afterEach(cleanup);

const client: StudioClient = {
  mode: "preview",
  agent: {} as NonNullable<StudioClient["agent"]>,
  listCommands: async () => [],
  invokeCommand: async () => ({}),
  subscribeStudioEvents: () => () => {},
};

function Host() {
  const [draft, setDraft] = useState<Draft>({ text: "", attachments: [] });
  return (
    <Composer
      client={client}
      projectId="p"
      romSize={8192}
      schemas={[]}
      draft={draft}
      onDraftChange={setDraft}
      inputRef={useRef<HTMLTextAreaElement>(null)}
      streaming={false}
      onSend={onSend}
      onStop={() => {}}
      agentStatus={null}
    />
  );
}

const type = (value: string) => {
  const box = screen.getByRole("textbox", { name: "Message" });
  fireEvent.change(box, { target: { value, selectionStart: value.length } });
  return box;
};

it("attaches the bytes named after @ instead of sending", async () => {
  render(<Host />);
  const box = type("Look at @0x100-0x10F");
  await screen.findByRole("option");
  fireEvent.keyDown(box, { key: "Enter" });
  expect(onSend).not.toHaveBeenCalled();
  expect(screen.getByRole("list", { name: "Attached" }).children).toHaveLength(1);
  expect((box as HTMLTextAreaElement).value).toBe("Look at ");
  fireEvent.keyDown(box, { key: "Enter" });
  expect(onSend).toHaveBeenCalledTimes(1);
});

it("does not send on the Enter that accepts a word in an input method", () => {
  render(<Host />);
  const box = type("てき");
  const accept = createEvent.keyDown(box, { key: "Enter" });
  Object.defineProperty(accept, "isComposing", { value: true });
  fireEvent(box, accept);
  expect(onSend).not.toHaveBeenCalled();
});
