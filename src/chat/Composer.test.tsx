// @vitest-environment jsdom
import { act, cleanup, createEvent, fireEvent, render, screen } from "@testing-library/react";
import { useRef, useState } from "react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { Composer, type Draft } from "./Composer";

const onSend = vi.fn();
beforeEach(() => onSend.mockReset());
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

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

it("takes back only the attachment that is removed, and returns to the message", async () => {
  render(<Host />);
  for (const bytes of ["0x100-0x10F", "0x200-0x20F"]) {
    type(`@${bytes}`);
    await screen.findByRole("option");
    fireEvent.keyDown(screen.getByRole("textbox", { name: "Message" }), { key: "Enter" });
  }
  const attached = screen.getByRole("list", { name: "Attached" });
  expect(attached.children).toHaveLength(2);
  const remove = screen.getAllByRole("button", { name: /^Remove/ })[0] as HTMLElement;
  remove.focus();
  fireEvent.click(remove);
  expect(attached.children).toHaveLength(1);
  expect(attached.textContent).toContain("0x00000200");
  expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Message" }));
});

it("does not send on the Enter that accepts a word in an input method", () => {
  render(<Host />);
  const box = type("てき");
  const accept = createEvent.keyDown(box, { key: "Enter" });
  Object.defineProperty(accept, "isComposing", { value: true });
  fireEvent(box, accept);
  expect(onSend).not.toHaveBeenCalled();
});

it("fits half-typed text again when the box gets narrower", () => {
  const told: (() => void)[] = [];
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(run: () => void) {
        told.push(run);
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  let width = 600;
  vi.spyOn(Element.prototype, "clientWidth", "get").mockImplementation(() => width);
  vi.spyOn(Element.prototype, "scrollHeight", "get").mockImplementation(() => 24000 / width);
  render(<Host />);
  const input = screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Message" });
  expect(input.style.height).toBe("40px");
  width = 300;
  act(() => {
    for (const tell of told) tell();
  });
  expect(input.style.height).toBe("80px");
});

it("does nothing on an Enter that is held, but goes on with new lines", async () => {
  render(<Host />);
  const box = type("Hello");
  fireEvent.keyDown(box, { key: "Enter", repeat: true });
  expect(onSend).not.toHaveBeenCalled();
  // `fireEvent` answers whether the browser goes on, which adds the line.
  expect(fireEvent.keyDown(box, { key: "Enter", repeat: true, shiftKey: true })).toBe(true);
  type("@0x100");
  await screen.findByRole("option");
  expect(fireEvent.keyDown(box, { key: "Enter", repeat: true })).toBe(false);
  expect(screen.getByRole("list", { name: "Attached" }).children).toHaveLength(0);
});
