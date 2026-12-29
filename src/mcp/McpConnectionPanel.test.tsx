// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import {
  type TauriTransport,
  createPreviewStudioClient,
  createTauriStudioClient,
} from "../ipc/client";

const TOKEN = "c0ffee".repeat(10);
const CONNECTION = {
  url: "http://127.0.0.1:4242/mcp",
  manifest_path: "/Users/o'neil/App Support/mcp-session.json",
  shim_path: "/Applications/Cartridge/mcp-stdio-shim",
};
const STDIO_ARGS =
  "-- '/Applications/Cartridge/mcp-stdio-shim' --manifest '/Users/o'\\''neil/App Support/mcp-session.json'";
const agyCommand = (token: string) =>
  `agy mcp add --header "Authorization: Bearer ${token}" cartridge http://127.0.0.1:4242/mcp`;

let copied: string[] = [];

beforeEach(() => {
  copied = [];
  vi.stubGlobal(
    "ClipboardItem",
    class {
      constructor(readonly parts: Record<string, Promise<Blob>>) {}
    },
  );
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: {
      write: async ([item]: { parts: Record<string, Promise<Blob>> }[]) => {
        const blob = await item?.parts["text/plain"];
        const reader = new FileReader();
        await new Promise((resolve) => {
          reader.onload = resolve;
          reader.readAsText(blob as Blob);
        });
        copied.push(String(reader.result));
      },
    },
  });
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

async function openPanel(overrides: Record<string, () => unknown> = {}) {
  const replies: Record<string, () => unknown> = {
    mcp_connection: () => CONNECTION,
    mcp_session_token: () => TOKEN,
    mcp_outside_agents: () => [],
    command_invoke: () => [],
    ...overrides,
  };
  const invoke = vi.fn<TauriTransport["invoke"]>(async (cmd) => replies[cmd]?.());
  const client = createTauriStudioClient({ invoke, listen: async () => () => {} });
  render(<App client={client} pickRom={async () => null} />);
  fireEvent.click(screen.getByRole("button", { name: "Project menu" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "Agent settings…" }));
  await screen.findByRole("dialog");
  const tokenReads = () => invoke.mock.calls.filter(([cmd]) => cmd === "mcp_session_token").length;
  return { tokenReads };
}

const page = () => document.body.textContent ?? "";
const press = (name: string) => fireEvent.click(screen.getByRole("button", { name }));

describe("MCP connection panel", () => {
  it("shows the endpoint and a command per client without reading the token", async () => {
    const { tokenReads } = await openPanel();
    await waitFor(() => expect(page()).toContain(CONNECTION.url));
    expect(page()).toContain(`claude mcp add --scope user cartridge ${STDIO_ARGS}`);
    expect(page()).toContain(`codex mcp add cartridge ${STDIO_ARGS}`);
    expect(page()).toContain(agyCommand("••••••••"));
    // A built-in copy button on the masked text would hand out a command that can't work.
    expect(screen.queryByRole("button", { name: "Copy code" })).toBeNull();
    expect(tokenReads()).toBe(0);
  });

  it("shows the token on request, hides it again, and forgets it on close", async () => {
    await openPanel();
    fireEvent.click(await screen.findByRole("button", { name: "Show token" }));
    await waitFor(() => expect(page()).toContain(agyCommand(TOKEN)));
    press("Hide token");
    expect(page()).not.toContain(TOKEN);

    press("Show token");
    await waitFor(() => expect(page()).toContain(TOKEN));
    press("Close");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    fireEvent.click(screen.getByRole("button", { name: "Project menu" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Agent settings…" }));
    expect(await screen.findByRole("button", { name: "Show token" })).toBeTruthy();
    expect(page()).not.toContain(TOKEN);
  });

  it("keeps the token hidden when an earlier read finishes after Hide", async () => {
    const finish: (() => void)[] = [];
    await openPanel({
      mcp_session_token: () => new Promise((resolve) => finish.push(() => resolve(TOKEN))),
    });
    fireEvent.click(await screen.findByRole("button", { name: "Show token" }));
    press("Show token");
    finish[0]?.();
    fireEvent.click(await screen.findByRole("button", { name: "Hide token" }));
    finish[1]?.();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(page()).not.toContain(TOKEN);
  });

  it("starts the copy inside the click, before the token arrives", async () => {
    await openPanel({ mcp_session_token: () => new Promise(() => {}) });
    const write = vi.spyOn(navigator.clipboard, "write");
    fireEvent.click(await screen.findByRole("button", { name: "Copy agy command" }));
    expect(write).toHaveBeenCalledTimes(1);
  });

  it.each([
    ["C:\\Program Files\\Cartridge", "C:\\Program Files\\Cartridge"],
    ["\\\\server\\share", "\\\\server\\share"],
    ["C:\\Users\\$dev`s", "C:\\Users\\`$dev``s"],
    ["C:\\Users\\“dev”", "C:\\Users\\`“dev`”"],
  ])("quotes %s for Windows shells", async (dir, quoted) => {
    await openPanel({
      mcp_connection: () => ({
        ...CONNECTION,
        manifest_path: `${dir}\\mcp-session.json`,
        shim_path: `${dir}\\mcp-stdio-shim.exe`,
      }),
    });
    const command = `codex mcp add cartridge "--" "${quoted}\\mcp-stdio-shim.exe" --manifest "${quoted}\\mcp-session.json"`;
    await waitFor(() => expect(page()).toContain(command));
  });

  it("copies the working agy command while the screen stays masked", async () => {
    await openPanel();
    fireEvent.click(await screen.findByRole("button", { name: "Copy agy command" }));
    await waitFor(() => expect(copied).toEqual([agyCommand(TOKEN)]));
    expect(await screen.findByText("Copied, token included.")).toBeTruthy();
    expect(page()).not.toContain(TOKEN);
  });

  it("says so when the token can't be read or the endpoint is unknown", async () => {
    const broken = () => {
      throw { code: "INTERNAL", message: "no session" };
    };
    await openPanel({ mcp_session_token: broken });
    fireEvent.click(await screen.findByRole("button", { name: "Copy agy command" }));
    expect((await screen.findByRole("alert")).textContent).toContain("no session");
    expect(copied).toEqual([]);
    cleanup();

    await openPanel({ mcp_connection: broken });
    expect((await screen.findByRole("alert")).textContent).toContain("no session");
  });

  it("falls back to the PATH and says how to get the helper when it is missing", async () => {
    await openPanel({ mcp_connection: () => ({ ...CONNECTION, shim_path: null }) });
    await waitFor(() => expect(page()).toContain("cargo build -p mcp-stdio-shim"));
    expect(page()).toContain("codex mcp add cartridge -- mcp-stdio-shim --manifest");
  });

  it("is absent in the browser preview, which has no server", () => {
    render(<App client={createPreviewStudioClient()} />);
    expect(screen.queryByRole("button", { name: "Agent settings…" })).toBeNull();
  });

  it("suppresses Cmd+K command palette while the MCP dialog is open", async () => {
    await openPanel();
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    expect(document.querySelector('[aria-label="Find a record"]')).toBeNull();
  });

  it("says which agents are installed and connected", async () => {
    await openPanel({
      mcp_outside_agents: () => [
        { id: "claude", installed: true, registration: "current" },
        { id: "codex", installed: true, registration: "outdated" },
        { id: "agy", installed: false, registration: "none" },
      ],
    });
    expect(await screen.findByText("Claude Code is connected.")).toBeTruthy();
    expect(screen.getByText("Codex CLI is set up for another copy of Cartridge.")).toBeTruthy();
    expect(screen.getByText("agy was not found on this computer.")).toBeTruthy();
  });

  it("says when Cartridge is turned off in an agent's settings", async () => {
    await openPanel({
      mcp_outside_agents: () => [{ id: "codex", installed: true, registration: "disabled" }],
    });
    expect(
      await screen.findByText("Cartridge is turned off in Codex CLI's settings."),
    ).toBeTruthy();
  });

  it("still offers the commands when agents can't be checked", async () => {
    await openPanel({
      mcp_outside_agents: () => {
        throw { code: "IO_ERROR", message: "no home folder" };
      },
    });
    expect(await screen.findByRole("button", { name: "Copy Claude Code command" })).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  const INSTALLED = [
    { id: "claude", installed: true, registration: "none" },
    { id: "codex", installed: true, registration: "outdated" },
    { id: "agy", installed: true, registration: "none" },
  ];

  it("connects an installed agent on a click, and only that one", async () => {
    const connect = vi.fn(() => ({ id: "claude", installed: true, registration: "current" }));
    await openPanel({ mcp_outside_agents: () => INSTALLED, mcp_connect_agent: connect });
    fireEvent.click(await screen.findByRole("button", { name: "Connect Claude Code" }));

    expect(await screen.findByText(/Claude Code is connected/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Connect Claude Code" })).toBeNull();
    expect(screen.getByRole("button", { name: "Connect Codex CLI" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Connect agy" })).toBeNull();
    expect(connect).toHaveBeenCalledTimes(1);
  });

  it("offers Connect for an agent that has Cartridge turned off", async () => {
    await openPanel({
      mcp_outside_agents: () => [{ id: "codex", installed: true, registration: "disabled" }],
    });
    expect(await screen.findByRole("button", { name: "Connect Codex CLI" })).toBeTruthy();
  });

  it("says why connecting failed and lets the user try again", async () => {
    await openPanel({
      mcp_outside_agents: () => INSTALLED,
      mcp_connect_agent: () => {
        throw { code: "CONFIG_CHANGED", message: "The settings changed while saving." };
      },
    });
    fireEvent.click(await screen.findByRole("button", { name: "Connect Codex CLI" }));
    expect((await screen.findByRole("alert")).textContent).toContain("changed while saving");
    expect(screen.getByRole("button", { name: "Connect Codex CLI" })).toBeTruthy();
  });

  it("offers no Connect button without the helper it needs", async () => {
    await openPanel({
      mcp_connection: () => ({ ...CONNECTION, shim_path: null }),
      mcp_outside_agents: () => INSTALLED,
    });
    expect(await screen.findByText("Claude Code is installed.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Connect C/ })).toBeNull();
  });
});
