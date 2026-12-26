// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { McpAccess } from "../ipc/client";
import type { ProjectSnapshot } from "../ipc/types";
import { stubDrawing } from "../testing/fakePictures";
import { type FakeStudioOptions, createFakeStudio } from "../testing/fakeStudio";

const resize = (width: number) => {
  window.innerWidth = width;
  window.dispatchEvent(new Event("resize"));
};

beforeEach(() => {
  resize(1440);
  vi.stubGlobal("localStorage", window.sessionStorage);
  localStorage.clear();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const chat = () => screen.getByRole("main", { name: "Agent chat" });
const message = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Message" });
const askingToDiscard = () => screen.findByRole("dialog", { name: "Discard unsaved edits?" });
const drawer = () => screen.queryByRole("complementary", { name: / panel$/ });
const dock = () => screen.queryByRole("complementary", { name: "Emulator" });
const tool = (name: string) =>
  within(screen.getByRole("navigation", { name: "Tools" })).getByRole("button", { name });
const press = (key: string, init: KeyboardEventInit = { metaKey: true }) =>
  fireEvent.keyDown(document.activeElement ?? document.body, { key, bubbles: true, ...init });

async function openWorkspace(options?: FakeStudioOptions) {
  const studio = createFakeStudio(options);
  render(<App client={studio.client} initialProjectId="fake-dungeon" />);
  await screen.findByRole("heading", { name: "Lantern Keep · Original" });
  return studio;
}

async function editClayKnight() {
  fireEvent.click(tool("Records"));
  fireEvent.click(await screen.findByRole("button", { name: /Clay Knight/ }));
  const level = await screen.findByLabelText<HTMLInputElement>("Level");
  fireEvent.change(level, { target: { value: "20" } });
  await screen.findByText("1 change, not saved");
  return level;
}

/** Has the agent suggest a level for Clay Knight, then changes it in the Records panel. */
async function editSuggestionInRecords() {
  await askAgent();
  fireEvent.click(tool("Records"));
  fireEvent.click(await screen.findByRole("button", { name: /Clay Knight/ }));
  const suggestion = await within(drawer() as HTMLElement).findByRole("article");
  const card = within(suggestion);
  const level = await card.findByLabelText<HTMLInputElement>("Level");
  fireEvent.change(level, { target: { value: "20" } });
  await card.findByRole("button", { name: "Approve with edits" });
  return { card, level };
}

async function askAgent() {
  fireEvent.change(message(), { target: { value: "Make it fair" } });
  fireEvent.click(screen.getByRole("button", { name: "Send" }));
  // The agent looks things up and explains itself before it suggests anything.
  return within(await screen.findByRole("article", { name: /Clay Knight/ }, { timeout: 4000 }));
}

async function approve(card: Awaited<ReturnType<typeof askAgent>>) {
  const button = card.getByRole<HTMLButtonElement>("button", { name: "Approve" });
  await waitFor(() => expect(button.disabled).toBe(false));
  fireEvent.click(button);
}

/** Two projects of the same game in one library: Lantern Keep and Tide Keep. */
function twoProjects(options: FakeStudioOptions = {}) {
  const { client } = createFakeStudio({ mode: "tauri", ...options });
  const invoke = client.invokeCommand;
  client.invokeCommand = async (name, params) => {
    if (name === "rom_library_list") return { items: [], next_offset: null };
    const { project, ...rest } = (await invoke("project_get", {})) as ProjectSnapshot;
    const other = { ...project, id: "other", title: "Tide Keep" };
    const profile = { layer: 1, profile_id: null, profile_title: null, downgrade_reason: null };
    if (name === "project_list") return [project, other].map((p) => ({ ...p, ...profile }));
    const wantsOther = params.project_id === "other";
    if (wantsOther && /^project_(get|open)$/.test(name)) return { ...rest, project: other };
    const answer = await invoke(name, params);
    const names = answer !== null && typeof answer === "object" && "project_id" in answer;
    return wantsOther && names ? { ...answer, project_id: "other" } : answer;
  };
  return client;
}

describe("landing", () => {
  it("opens a ROM straight into the chat, with the message box ready", async () => {
    const { client } = createFakeStudio({ mode: "tauri" });
    const invoke = client.invokeCommand;
    client.invokeCommand = async (name, params) => {
      if (name === "rom_library_list") return { items: [], next_offset: null };
      if (name === "project_import") return invoke("project_open", {});
      if (name !== "rom_probe") return invoke(name, params);
      const { header } = (await invoke("project_get", {})) as ProjectSnapshot;
      const profile = { profile_id: null, profile_title: null, downgrade_reason: null };
      return { header, layer: 1, capabilities: [], ...profile };
    };
    render(<App client={client} pickRom={async () => "/games/lantern.gba"} />);
    expect(screen.queryByRole("textbox", { name: "Message" })).toBeNull();

    fireEvent.click(await screen.findByRole("button", { name: "+ New Project" }));
    fireEvent.click(await screen.findByRole("button", { name: "Choose .gba file" }));
    fireEvent.click(await screen.findByRole("button", { name: "Create project" }));

    await waitFor(() => expect(document.activeElement).toBe(message()));
    expect(chat()).toBeTruthy();
    expect(drawer()).toBeNull();
    expect(dock()).toBeTruthy();
  });

  it("goes to the library and back without losing the chat's draft", async () => {
    await openWorkspace({ mode: "tauri" });
    fireEvent.change(message(), { target: { value: "half a thought" } });
    fireEvent.click(tool("Library"));
    expect(await screen.findByRole("heading", { name: "Library" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Back to Lantern Keep" }));
    expect(message().value).toBe("half a thought");
  });

  it("tells MCP clients the library is showing, and Escape leaves it with focus in the chat", async () => {
    const { calls } = await openWorkspace({ mode: "tauri" });
    fireEvent.click(tool("Library"));
    (await screen.findByRole("button", { name: "Back to Lantern Keep" })).focus();
    const pane = () =>
      calls.filter(([name]) => name === "workspace_state_sync").at(-1)?.[1].active_pane;
    await waitFor(() => expect(pane()).toBe("library"));
    press("Escape", {});
    expect(document.activeElement).toBe(message());
  });

  it("tells MCP clients which pane is open by the name ui_navigate takes", async () => {
    const { calls } = await openWorkspace({ mode: "tauri" });
    const pane = () =>
      calls.filter(([name]) => name === "workspace_state_sync").at(-1)?.[1].active_pane;
    fireEvent.click(tool("Records"));
    await waitFor(() => expect(pane()).toBe("records"));
    fireEvent.click(tool("Bytes"));
    await waitFor(() => expect(pane()).toBe("bytes"));
  });

  it("puts focus in the chat of another project opened from the library", async () => {
    const client = twoProjects();
    render(<App client={client} initialProjectId="fake-dungeon" />);
    await screen.findByRole("heading", { name: "Lantern Keep · Original" });
    fireEvent.click(tool("Library"));
    const open = await screen.findByRole("button", { name: "Open Tide Keep" });
    open.focus();
    fireEvent.click(open);
    await screen.findByRole("heading", { name: "Tide Keep · Original" });
    await waitFor(() => expect(document.activeElement).toBe(message()));
  });

  it("starts another project on its own first map, with nobody picked", async () => {
    const capabilities = [{ kind: "map_view", available: true, reason: null }] as const;
    render(<App client={twoProjects({ capabilities })} initialProjectId="fake-dungeon" />);
    await screen.findByRole("heading", { name: "Lantern Keep · Original" });
    fireEvent.click(tool("Map"));
    const map = () => screen.getByRole<HTMLInputElement>("combobox", { name: "Map" });
    await waitFor(() => expect(map().value).toBe("Lower Stair"));
    map().focus();
    fireEvent.input(map(), { target: { value: "hold" }, inputType: "insertText" });
    fireEvent.click(await screen.findByRole("option", { name: "Hold" }));
    fireEvent.click(await screen.findByRole("button", { name: /^Door.*\(/ }));
    expect(screen.getByRole("heading", { name: "Door" })).toBeTruthy();

    fireEvent.click(tool("Library"));
    fireEvent.click(await screen.findByRole("button", { name: "Open Tide Keep" }));
    await screen.findByRole("heading", { name: "Tide Keep · Original" });
    await waitFor(() => expect(map().value).toBe("Lower Stair"));
    await screen.findByRole("button", { name: /MOSS WARDEN.*\(/ });
    expect(screen.queryByRole("button", { name: "‹ On this map" })).toBeNull();
  });
});

describe("drawer and dock", () => {
  it("keeps unsaved edits through every way of hiding them", async () => {
    await openWorkspace();
    const level = await editClayKnight();

    fireEvent.click(tool("Bytes"));
    fireEvent.click(tool("Bytes"));
    expect(drawer()).toBeNull();
    press("e");
    press("e");
    act(() => resize(900));
    act(() => resize(1440));
    press("b");
    fireEvent.click(tool("Records"));

    expect(screen.getByLabelText<HTMLInputElement>("Level")).toBe(level);
    expect(level.value).toBe("20");
    expect(screen.getByText("1 change, not saved")).toBeTruthy();
  });

  it("remembers whether the preview was open", async () => {
    await openWorkspace();
    fireEvent.click(screen.getByRole("button", { name: "Hide emulator" }));
    expect(dock()).toBeNull();
    cleanup();
    await openWorkspace();
    expect(dock()).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Show emulator" }));
    expect(dock()).toBeTruthy();
  });

  it("shows one pane at a time over the chat in a narrow window", async () => {
    act(() => resize(1024));
    await openWorkspace();
    expect(dock()).toBeNull();
    fireEvent.click(tool("Changes"));
    expect(document.activeElement).toBe(drawer());
    press("e");
    expect(drawer()).toBeNull();
    expect(document.activeElement).toBe(dock());
    press("Escape", {});
    expect(dock()).toBeNull();
    expect(chat()).toBeTruthy();
  });

  it("keeps a width you chose", async () => {
    window.innerWidth = 2400;
    const mapWidth = async (stored: string | null) => {
      if (stored) localStorage.setItem("cartridge.ui.widths", stored);
      const capabilities = [{ kind: "map_view", available: true, reason: null }] as const;
      const { client } = createFakeStudio({ capabilities });
      const { unmount } = render(<App client={client} initialProjectId="fake-dungeon" />);
      await screen.findByRole("main", { name: "Agent chat" });
      fireEvent.click(tool("Map"));
      const width = document.getElementById("ws-drawer")?.style.getPropertyValue("--ws-pane-width");
      unmount();
      return width;
    };
    expect(await mapWidth(null)).toBe("860px");
    expect(await mapWidth('{"map":560}')).toBe("560px");
  });

  it("resets a dragged width on double-click", async () => {
    await openWorkspace();
    fireEvent.click(tool("Records"));
    const handle = screen.getByRole("separator", { name: "Resize side panel" });
    const start = handle.getAttribute("aria-valuenow");
    fireEvent.keyDown(handle, { key: "ArrowRight" });
    expect(handle.getAttribute("aria-valuenow")).not.toBe(start);
    fireEvent.doubleClick(handle);
    expect(handle.getAttribute("aria-valuenow")).toBe(start);
  });
});

describe("focus", () => {
  it("stays in the panel when going back to all records", async () => {
    await openWorkspace();
    fireEvent.click(tool("Records"));
    fireEvent.click(await screen.findByRole("button", { name: /Clay Knight/ }));
    const back = await screen.findByRole("button", { name: /All records/ });
    back.focus();
    fireEvent.click(back);
    await waitFor(() => expect(document.activeElement).toBe(drawer()));
  });

  it("goes back to the opener when a pane closes from its resize handle", async () => {
    await openWorkspace();
    message().focus();
    press("b");
    screen.getByRole("separator", { name: "Resize side panel" }).focus();
    press("b");
    expect(document.activeElement).toBe(message());
    screen.getByRole("separator", { name: "Resize emulator" }).focus();
    press("e");
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Show emulator" }));
  });

  it("leaves the emulator when a narrower window hides it", async () => {
    await openWorkspace();
    within(dock() as HTMLElement)
      .getByRole("button", { name: "Play" })
      .focus();
    act(() => resize(1024));
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Show emulator" }));
  });

  it("doesn't reopen a panel closed while following the agent", async () => {
    const { emit } = await openWorkspace();
    fireEvent.click(screen.getByRole("button", { name: "Follow agent" }));
    act(() => emit("agent.focus", { entity_type: "enemies", entity_id: "2", summary: "" }));
    expect(drawer()).toBeTruthy();
    press("b");
    act(() => resize(1024));
    act(() => resize(1440));
    expect(drawer()).toBeNull();
    act(() => emit("agent.focus", { entity_type: "enemies", entity_id: "1", summary: "" }));
    expect(drawer()).toBeTruthy();
  });
});

describe("a pane the agent points to", () => {
  const follow = () => fireEvent.click(screen.getByRole("button", { name: "Follow agent" }));
  const shown = () => drawer()?.getAttribute("aria-label") ?? null;

  it("opens while following, without moving focus", async () => {
    const { emit } = await openWorkspace();
    follow();
    message().focus();
    const panes = { map: "Map", bytes: "Bytes", changes: "Changes", checkpoints: "Checkpoints" };
    for (const [pane, label] of Object.entries({ ...panes, records: "Records" })) {
      act(() => emit("ui.navigate", { pane, entity_type: null, entity_id: null }));
      expect(shown()).toBe(`${label} panel`);
      expect(document.activeElement).toBe(message());
    }
    act(() => emit("ui.navigate", { pane: "records", entity_type: "enemies", entity_id: "2" }));
    expect(await screen.findByRole("form", { name: "Enemies record" })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Clay Knight" })).toBeTruthy();
    expect(document.activeElement).toBe(message());
  });

  it("shows the last place the agent went when it moves twice at once", async () => {
    const { emit } = await openWorkspace();
    follow();
    const focus = { entity_type: "enemies", entity_id: "2", summary: "" };
    act(() => {
      emit("ui.navigate", { pane: "map" });
      emit("agent.focus", focus);
    });
    expect(shown()).toBe("Records panel");
    act(() => {
      emit("agent.focus", focus);
      emit("ui.navigate", { pane: "map" });
    });
    expect(shown()).toBe("Map panel");
  });

  it("stays closed when not following, and when following starts later", async () => {
    const { emit } = await openWorkspace();
    act(() => emit("ui.navigate", { pane: "map" }));
    expect(drawer()).toBeNull();
    follow();
    expect(drawer()).toBeNull();
    act(() => emit("ui.navigate", { pane: "map" }));
    press("b");
    follow();
    follow();
    expect(drawer()).toBeNull();
  });

  it("stays closed in a narrow window, even once it is wide again", async () => {
    const { emit } = await openWorkspace();
    follow();
    act(() => resize(1024));
    act(() => emit("ui.navigate", { pane: "map" }));
    act(() => resize(1440));
    expect(drawer()).toBeNull();
  });

  it("leaves unsaved edits on screen", async () => {
    const { emit } = await openWorkspace();
    follow();
    const level = await editClayKnight();
    act(() => emit("ui.navigate", { pane: "map" }));
    act(() => emit("ui.navigate", { pane: "records", entity_type: "enemies", entity_id: "1" }));
    expect(shown()).toBe("Records panel");
    expect(screen.getByLabelText("Level")).toBe(level);
    expect(level.value).toBe("20");
  });
});

describe("edits to a suggestion in the Records panel", () => {
  const events = [
    ["ui.navigate", { pane: "map", entity_type: null, entity_id: null }],
    ["ui.navigate", { pane: "records", entity_type: "enemies", entity_id: "1" }],
    ["agent.focus", { pane: null, entity_type: "enemies", entity_id: "1", summary: "" }],
  ] as const;

  it.each(events)("let the agent move on through %s %o, and are kept", async (kind, payload) => {
    const { emit } = await openWorkspace();
    const { level } = await editSuggestionInRecords();
    fireEvent.click(screen.getByRole("button", { name: "Follow agent" }));
    act(() => emit(kind, payload));
    if (payload.pane === "map") expect(drawer()?.getAttribute("aria-label")).toBe("Map panel");
    else await waitFor(() => expect(level.isConnected).toBe(false));
    const chat = within(screen.getByRole("main", { name: "Agent chat" }));
    expect(chat.getByLabelText<HTMLInputElement>("Level").value).toBe("20");
  });

  it("are kept when the person leaves the record, without asking", async () => {
    await openWorkspace();
    const { level } = await editSuggestionInRecords();
    fireEvent.click(screen.getByRole("button", { name: /All records/ }));
    await waitFor(() => expect(level.isConnected).toBe(false));
    expect(screen.queryByRole("dialog")).toBeNull();
    const chat = within(screen.getByRole("main", { name: "Agent chat" }));
    expect(chat.getByLabelText<HTMLInputElement>("Level").value).toBe("20");
  });

  it("are saved without asking, and stop counting once they are", async () => {
    const studio = await openWorkspace();
    const { card } = await editSuggestionInRecords();
    fireEvent.click(card.getByRole("button", { name: "Approve with edits" }));
    await screen.findByText("Lantern Keep · v1");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(studio.headRev()).toBe(1);
    fireEvent.click(screen.getByRole("button", { name: /All records/ }));
    expect(await screen.findByRole("button", { name: /Moss Guard/ })).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("don't keep approving it from asking about the record's own edits", async () => {
    const studio = await openWorkspace();
    const { card } = await editSuggestionInRecords();
    const own = screen.getAllByLabelText("Hit points").at(-1) as HTMLElement;
    fireEvent.change(own, { target: { value: "99" } });
    await screen.findByText("1 change, not saved");
    fireEvent.click(card.getByRole("button", { name: "Approve with edits" }));
    expect(await askingToDiscard()).toBeTruthy();
    expect(studio.headRev()).toBe(0);
  });
});

describe("the keyboard inside the panel", () => {
  const events = [
    ["ui.navigate", { pane: "changes", entity_type: null, entity_id: null }],
    ["agent.focus", { entity_type: "enemies", entity_id: "1", summary: "" }],
  ] as const;

  it.each(events)("keeps its place and its text through %s", async (kind, payload) => {
    const { emit } = await openWorkspace();
    fireEvent.click(screen.getByRole("button", { name: "Follow agent" }));
    fireEvent.click(tool("Bytes"));
    const offset = await screen.findByLabelText<HTMLInputElement>("Go to offset");
    act(() => offset.focus());
    fireEvent.change(offset, { target: { value: "0x1" } });
    act(() => emit(kind, payload));
    expect(document.activeElement).toBe(offset);
    expect(offset.value).toBe("0x1");
    expect(drawer()?.getAttribute("aria-label")).toBe("Bytes panel");

    act(() => offset.blur());
    act(() => emit(kind, payload));
    expect(drawer()?.getAttribute("aria-label")).not.toBe("Bytes panel");
  });

  it("keeps the open record and its scroll position", async () => {
    const { emit } = await openWorkspace();
    fireEvent.click(tool("Records"));
    fireEvent.click(await screen.findByRole("button", { name: /Clay Knight/ }));
    const level = await screen.findByLabelText<HTMLInputElement>("Level");
    fireEvent.click(screen.getByRole("button", { name: "Follow agent" }));
    act(() => level.focus());
    const pane = level.closest<HTMLElement>(".ws-pane-body");
    if (!pane) throw new Error("the panel has no scrolling body");
    pane.style.overflowY = "auto";
    Object.defineProperty(pane, "scrollHeight", { value: 1000 });
    Object.defineProperty(pane, "clientHeight", { value: 400 });
    pane.getBoundingClientRect = () => new DOMRect(0, 100, 300, 400);
    screen.getByRole("form").getBoundingClientRect = () => new DOMRect(0, 128, 300, 900);
    const show = (entity_id: string) =>
      act(() => emit("agent.focus", { entity_type: "enemies", entity_id, summary: "" }));
    show("1");
    expect(level.isConnected).toBe(true);
    show("2");
    expect(pane.scrollTop).toBe(0);
    act(() => level.blur());
    show("2");
    expect(pane.scrollTop).toBe(28);
  });
});

describe("keyboard", () => {
  it("toggles the drawer, and Escape gives focus back to where it was", async () => {
    await openWorkspace();
    message().focus();
    press("b");
    const close = within(drawer() as HTMLElement).getByRole("button", { name: "Close side panel" });
    close.focus();
    press("Escape", {});
    expect(drawer()).toBeNull();
    expect(document.activeElement).toBe(message());
  });

  it("closes a panel on Escape without stopping the agent, which takes a second press", async () => {
    const { client } = createFakeStudio();
    const cancelInFlight = vi.fn(async () => {});
    render(<App client={{ ...client, mcp: { cancelInFlight } as unknown as McpAccess }} />);
    await screen.findByRole("heading", { name: "Lantern Keep · Original" });
    fireEvent.click(tool("Bytes"));
    expect(drawer()).toBeTruthy();

    press("Escape", {});
    expect(drawer()).toBeNull();
    press("Escape", { repeat: true });
    expect(cancelInFlight).not.toHaveBeenCalled();
    press("Escape", {});
    expect(cancelInFlight).toHaveBeenCalledTimes(1);
  });

  it("closes a panel on Escape from the message box before it stops the agent's reply", async () => {
    const { client } = createFakeStudio();
    const cancelTurn = vi.fn(async () => true);
    const sendMessage = () => new Promise<never>(() => {});
    const agent = client.agent && { ...client.agent, sendMessage, cancelTurn };
    render(<App client={{ ...client, agent }} initialProjectId="fake-dungeon" />);
    await screen.findByRole("heading", { name: "Lantern Keep · Original" });
    fireEvent.change(message(), { target: { value: "Make it fair" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await within(chat()).findByRole("button", { name: /^Stop/ });
    act(() => message().focus());
    press("b");
    expect(drawer()).toBeTruthy();

    press("Escape", {});
    expect(drawer()).toBeNull();
    press("Escape", { repeat: true });
    expect(cancelTurn).not.toHaveBeenCalled();
    press("Escape", {});
    expect(cancelTurn).toHaveBeenCalledTimes(1);
  });

  it("closes a panel on Escape after a list was used, and with a tooltip showing", async () => {
    const { client } = createFakeStudio();
    const cancelInFlight = vi.fn(async () => {});
    render(<App client={{ ...client, mcp: { cancelInFlight } as unknown as McpAccess }} />);
    await screen.findByRole("heading", { name: "Lantern Keep · Original" });
    const list = await screen.findByRole("combobox", { name: /Save slot/ });
    act(() => list.focus());
    act(() => message().focus());
    press("b");
    press("Escape", {});
    expect(drawer()).toBeNull();

    press("b");
    act(() => tool("Bytes").focus());
    await waitFor(() => expect(document.querySelector(".kb-tooltip")).toBeTruthy());
    press("Escape", {});
    await waitFor(() => expect(document.querySelector(".kb-tooltip")).toBeNull());
    press("Escape", {});
    expect(drawer()).toBeNull();
    expect(cancelInFlight).not.toHaveBeenCalled();
  });

  it("doesn't stop the agent with the Escape that closed a panel, held under a tooltip", async () => {
    const { client } = createFakeStudio();
    const cancelInFlight = vi.fn(async () => {});
    render(<App client={{ ...client, mcp: { cancelInFlight } as unknown as McpAccess }} />);
    await screen.findByRole("heading", { name: "Lantern Keep · Original" });
    press("b");
    press("Escape", {});
    expect(drawer()).toBeNull();
    // The focus goes back to what opened the panel, which then says what it is.
    act(() => tool("Bytes").focus());
    await waitFor(() => expect(document.querySelector(".kb-tooltip")).toBeTruthy());
    press("Escape", { repeat: true });
    expect(cancelInFlight).not.toHaveBeenCalled();
  });

  it("keeps the palette away while a question is on screen", async () => {
    await openWorkspace();
    await editClayKnight();
    const card = await askAgent();
    await approve(card);
    await askingToDiscard();
    press("k");
    await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
    expect(screen.queryByRole("dialog", { name: "Find a record", hidden: true })).toBeNull();
  });

  it("closes only the top surface on Escape", async () => {
    await openWorkspace();
    press("b");
    press("k");
    const palette = await screen.findByRole("dialog", { name: "Find a record" });
    fireEvent.keyDown(within(palette).getByRole("combobox"), { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(drawer()).toBeTruthy();
    press("Escape", {});
    expect(drawer()).toBeNull();
  });

  it("opens a palette pick in the drawer and moves focus there", async () => {
    await openWorkspace();
    message().focus();
    press("k");
    const palette = await screen.findByRole("dialog", { name: "Find a record" });
    fireEvent.click(await within(palette).findByRole("button", { name: /Tide Priest/ }));
    await waitFor(() => expect(document.activeElement).toBe(drawer()));
    expect(await screen.findByRole("form", { name: "Enemies record" })).toBeTruthy();
  });
});

describe("tuning", () => {
  it("approves in the chat, marks the new version and loads it into the game", async () => {
    const studio = await openWorkspace();
    fireEvent.click(await within(dock() as HTMLElement).findByRole("button", { name: "Play" }));
    await waitFor(() => expect(studio.runningRev()).toBe(0));

    const talk = within(chat());
    const card = await askAgent();
    expect((await card.findByLabelText<HTMLInputElement>("Level")).value).toBe("12");
    expect(card.getByRole("button", { name: "Put level back to 14" })).toBeTruthy();
    await approve(card);

    await screen.findByText("Lantern Keep · v1");
    expect(await talk.findByText("Saved as v1")).toBeTruthy();
    expect(studio.runningRev()).toBe(0);
    fireEvent.click(await talk.findByText("Load this version"));
    await waitFor(() => expect(studio.runningRev()).toBe(1));
    await waitFor(() => expect(talk.queryByText("Load this version")).toBeNull());
  });

  it("shows what the agent reads and suggests at the cartridge, and saves the version as it goes in", async () => {
    const patient = { timeout: 5000 };
    const { client, emit } = await openWorkspace();
    fireEvent.click(await within(dock() as HTMLElement).findByRole("button", { name: "Play" }));
    const controller = () => screen.getByRole("region", { name: "Controller" }).textContent;
    const cartridge = () => screen.getByRole("button", { name: /^Look inside/ }).ariaLabel;
    // Stepped by hand: a streamed reply redraws the app per word, too slow for some CI machines.
    const agentCalls = async (tool: string, params: Record<string, unknown>) => {
      const result = await client.invokeCommand(tool, { schema_id: "enemies", ...params });
      emit("agent.tool_call", { turn_id: "t1", call_id: tool, tool, status: "completed", result });
    };
    await act(() => agentCalls("entity_get_batch", { entity_ids: ["0", "1", "2"] }));
    expect(controller()).toContain("Agent has read 3 records");
    await act(() =>
      agentCalls("entity_propose", {
        entity_id: "2",
        expected_revision: 0,
        fields: { level: { kind: "u8", value: 12 } },
      }),
    );
    await waitFor(() => expect(controller()).toContain("1 suggestion waiting"), patient);

    const approveIt = await screen.findByRole<HTMLButtonElement>(
      "button",
      { name: "Approve" },
      patient,
    );
    await waitFor(() => expect(approveIt.disabled).toBe(false), patient);
    fireEvent.click(approveIt);
    await screen.findByRole("heading", { name: "Lantern Keep · v1" }, patient);
    expect(controller()).not.toContain("suggestion");
    expect(cartridge()).toContain("Latest version loaded, 0 saved versions");
    await waitFor(
      () => expect(cartridge()).toContain("Latest version not loaded, 1 saved version"),
      patient,
    );
  }, 20_000);

  it("does not present the player's own failed save as a suggestion", async () => {
    const { client } = createFakeStudio();
    const invoke = client.invokeCommand;
    client.invokeCommand = async (name, params) => {
      if (name === "changes_commit") throw { code: "INTERNAL", message: "disk is full" };
      return invoke(name, params);
    };
    render(<App client={client} initialProjectId="fake-dungeon" />);
    await screen.findByRole("heading", { name: "Lantern Keep · Original" });
    await editClayKnight();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByText("disk is full");
    expect(screen.queryByText(/suggestion waiting/)).toBeNull();
    const left = (await invoke("proposal_list", {})) as { status: string }[];
    expect(left.map((p) => p.status)).toEqual(["rejected"]);
  });

  it("loads the new version with Cmd+R while the preview is hidden", async () => {
    const studio = await openWorkspace();
    fireEvent.click(await within(dock() as HTMLElement).findByRole("button", { name: "Play" }));
    await waitFor(() => expect(studio.runningRev()).toBe(0));
    press("e");
    const card = await askAgent();
    await approve(card);
    await screen.findByText("Lantern Keep · v1");
    expect(press("r")).toBe(false);
    await waitFor(() => expect(studio.runningRev()).toBe(1));
  });

  it("opens the suggested record from the card, with focus on it", async () => {
    await openWorkspace();
    const card = await askAgent();
    fireEvent.click(card.getByRole("button", { name: "Open record" }));
    await waitFor(() => expect(document.activeElement).toBe(drawer()));
    expect((await screen.findByRole("form", { name: "Enemies record" })).textContent).toContain(
      "Clay Knight",
    );
  });

  it("shows the record's picture in the card and in the Records panel", async () => {
    stubDrawing();
    await openWorkspace();
    const card = await askAgent();
    expect(await card.findByRole("img", { name: /^Now: / })).toBeTruthy();
    expect(card.getByRole("img", { name: /^After: / })).toBeTruthy();
    fireEvent.click(card.getByRole("button", { name: "Open record" }));
    const form = await screen.findByRole("form", { name: "Enemies record" });
    await waitFor(() =>
      expect(within(form).getByRole<HTMLCanvasElement>("img", { name: "Guard" }).width).toBe(1),
    );
  });

  it("asks before an approval would drop unsaved edits", async () => {
    const studio = await openWorkspace();
    await editClayKnight();
    const card = await askAgent();
    await approve(card);
    expect(await askingToDiscard()).toBeTruthy();
    expect(studio.headRev()).toBe(0);
  });

  it("looks inside the cartridge without touching the running game", async () => {
    const studio = await openWorkspace();
    const preview = within(dock() as HTMLElement);
    fireEvent.click(await preview.findByRole("button", { name: "Play" }));
    await waitFor(() => expect(studio.runningRev()).toBe(0));
    const before = studio.calls.length;
    const cartridge = preview.getByRole("button", { name: /^Look inside Lantern Keep/ });
    cartridge.focus();
    fireEvent.click(cartridge);
    const inside = await screen.findByRole("dialog", { name: "Lantern Keep" });
    expect(within(inside).getByText("Loaded now")).toBeTruthy();
    // Panes isolate their own layers, so anything on top must mount outside them.
    expect(inside.closest(".ws-shell")).toBeNull();
    expect(studio.calls.slice(before).map(([name]) => name)).not.toContain("emu_pause");
    fireEvent.keyDown(inside, { key: "Escape" });
    await waitFor(() => expect(document.activeElement).toBe(cartridge));
  });

  it("shows the original game's bytes after edits, with a way back to the latest", async () => {
    const studio = await openWorkspace();
    const card = await askAgent();
    await approve(card);
    await waitFor(() => expect(studio.headRev()).toBe(1));
    const preview = within(dock() as HTMLElement);
    fireEvent.click(await preview.findByRole("button", { name: /^Look inside Lantern Keep/ }));
    const inside = within(await screen.findByRole("dialog", { name: "Lantern Keep" }));
    fireEvent.click(inside.getByRole("button", { name: "View bytes" }));
    expect(await screen.findByText(/^Original, \d+ bytes/)).toBeTruthy();

    const latest = screen.getByRole("button", { name: "Show latest" });
    latest.focus();
    fireEvent.click(latest);
    expect(await screen.findByText(/^v1, \d+ bytes/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Show latest" })).toBeNull();
    expect(document.activeElement).toBe(drawer());
  });
});
