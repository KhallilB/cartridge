// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../App";
import type { StudioClient } from "../ipc/client";
import { FAKE_PROJECT_ID, createFakeStudio } from "../testing/fakeStudio";

beforeEach(() => {
  window.innerWidth = 1440;
  vi.stubGlobal("localStorage", window.sessionStorage);
  localStorage.clear();
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function start() {
  const kinds = ["entity_read", "entity_edit", "byte_diff"];
  const capabilities = kinds.map((kind) => ({ kind, available: true, reason: null }));
  const studio = createFakeStudio({ capabilities: capabilities as never, configured: true });
  const app = (client: StudioClient) => <App client={client} initialProjectId={FAKE_PROJECT_ID} />;
  const { rerender } = render(app(studio.client));
  await screen.findByRole("main", { name: "Agent chat" });
  /** Opens the same project again from nothing, which closes the chat for a moment. */
  const connectAgain = () => rerender(app({ ...studio.client }));
  return { ...studio, connectAgain };
}
const box = () => screen.getByLabelText<HTMLTextAreaElement>("Message");
const press = () => fireEvent.keyDown(box(), { key: "Enter" });
const attached = () =>
  [...screen.getByRole("list", { name: "Attached" }).children].map((item) => item.textContent);
/** Types a message, and attaches a place in the game to it. */
async function write(text: string, offset: string) {
  const value = `${text} @${offset}`;
  fireEvent.change(box(), { target: { value, selectionStart: value.length } });
  await screen.findByRole("option");
  press();
}

/** Sends one message, and writes another before the first one fails. */
async function failLate(record: (studio: Awaited<ReturnType<typeof start>>) => void) {
  const studio = await start();
  const agent = studio.client.agent as NonNullable<StudioClient["agent"]>;
  let fail = () => {};
  vi.spyOn(agent, "sendMessage").mockReturnValue(
    new Promise((_, reject) => {
      fail = () => reject({ code: "NOT_CONFIGURED", message: "no key" });
    }),
  );
  await write("First", "0x10");
  press();
  await waitFor(() => expect(agent.sendMessage).toHaveBeenCalled());
  await write("Second", "0x20");
  await write(box().value.trim(), "0x10");
  record(studio);
  await act(async () => fail());
  expect((await screen.findByRole("alert")).textContent).toContain("no key");
}

it("gives back a message refused before it was recorded, with all that was written since", async () => {
  await failLate(() => {});
  expect(box().value).toBe("First \nSecond ");
  // What both of them had is attached once.
  expect(attached()).toEqual([
    expect.stringContaining("0x00000010"),
    expect.stringContaining("0x00000020"),
  ]);
});

it("doesn't write a recorded message again, also when a long turn pushed it out", async () => {
  await failLate(({ emit }) => {
    act(() => emit("agent.prompt", { turn_id: "t", text: "First" }));
    act(() => {
      for (let i = 0; i < 600; i += 1) emit("agent.tool_call", { turn_id: "t", call_id: `${i}` });
    });
    expect(screen.queryByText("First")).toBeNull();
  });
  expect(box().value).toBe("Second ");
  expect(attached()).toEqual([
    expect.stringContaining("0x00000020"),
    expect.stringContaining("0x00000010"),
  ]);
});

it("keeps the message while the project is connected again", async () => {
  const { connectAgain } = await start();
  fireEvent.change(box(), { target: { value: "Half a thought" } });
  connectAgain();
  await waitFor(() => expect(screen.queryByRole("main", { name: "Agent chat" })).toBeNull());
  await screen.findByRole("main", { name: "Agent chat" });
  expect(box().value).toBe("Half a thought");
});
