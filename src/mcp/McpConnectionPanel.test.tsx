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
    command_invoke: () => [],
    ...overrides,
  };
  const invoke = vi.fn<TauriTransport["invoke"]>(async (cmd) => replies[cmd]?.());
  const client = createTauriStudioClient({ invoke, listen: async () => () => {} });
  render(<App client={client} pickRom={async () => null} />);
  fireEvent.click(screen.getByRole("button", { name: /Project menu:/i }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "Connect MCP…" }));
  await screen.findByRole("dialog");
  const tokenReads = () => invoke.mock.calls.filter(([cmd]) => cmd === "mcp_session_token").length;
  return { tokenReads };
}

const page = () => document.body.textContent ?? "";
const press = (name: string) => fireEvent.click(screen.getByRole("button", { name }));

async function expandDetails(clientLabel: string) {
  const section = await screen.findByRole("region", { name: clientLabel });
  const btn = Array.from(section.querySelectorAll("button")).find(
    (b) => b.textContent === "Details",
  );
  if (!btn) throw new Error(`Details button not found for ${clientLabel}`);
  fireEvent.click(btn);
}

describe("MCP connection panel", () => {
  it("shows the endpoint and a command per client without reading the token", async () => {
    const { tokenReads } = await openPanel();
    await waitFor(() => expect(page()).toContain(CONNECTION.url));
    await expandDetails("Claude Code");
    await expandDetails("Codex CLI");
    await expandDetails("agy");
    expect(page()).toContain(`claude mcp add --scope user cartridge ${STDIO_ARGS}`);
    expect(page()).toContain(`codex mcp add cartridge ${STDIO_ARGS}`);
    expect(page()).toContain(agyCommand("••••••••"));
    // A built-in copy button on the masked text would hand out a command that can't work.
    expect(screen.queryByRole("button", { name: "Copy code" })).toBeNull();
    expect(tokenReads()).toBe(0);
  });

  it("shows the token on request, hides it again, and forgets it on close", async () => {
    await openPanel();
    await expandDetails("agy");
    fireEvent.click(await screen.findByRole("button", { name: "Show token" }));
    await waitFor(() => expect(page()).toContain(agyCommand(TOKEN)));
    press("Hide token");
    expect(page()).not.toContain(TOKEN);

    press("Show token");
    await waitFor(() => expect(page()).toContain(TOKEN));
    press("Close");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    fireEvent.click(screen.getByRole("button", { name: /Project menu:/i }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Connect MCP…" }));
    await expandDetails("agy");
    expect(await screen.findByRole("button", { name: "Show token" })).toBeTruthy();
    expect(page()).not.toContain(TOKEN);
  });

  it("keeps the token hidden when an earlier read finishes after Hide", async () => {
    const finish: (() => void)[] = [];
    await openPanel({
      mcp_session_token: () => new Promise((resolve) => finish.push(() => resolve(TOKEN))),
    });
    await expandDetails("agy");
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
    await expandDetails("agy");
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
    await expandDetails("Codex CLI");
    const command = `codex mcp add cartridge "--" "${quoted}\\mcp-stdio-shim.exe" --manifest "${quoted}\\mcp-session.json"`;
    await waitFor(() => expect(page()).toContain(command));
  });

  it("copies the working agy command while the screen stays masked", async () => {
    await openPanel();
    await expandDetails("agy");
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
    await expandDetails("agy");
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
    await expandDetails("Codex CLI");
    expect(page()).toContain("codex mcp add cartridge -- mcp-stdio-shim --manifest");
  });

  it("shows CLI health badges, recommended fix, and one-click Connect confirmation", async () => {
    let registered = false;
    await openPanel({
      mcp_detect_clients: () => [
        {
          id: "claude",
          label: "Claude Code",
          config_path: "/Users/dev/.claude.json",
          detected: true,
          registered,
          shim_ready: true,
          entry_preview: '{"mcpServers":{"cartridge":{}}}',
        },
      ],
      mcp_check_cli_agents: () => [
        {
          id: "claude",
          label: "Claude Code",
          executable: "claude",
          executable_path: "/usr/local/bin/claude",
          version: "1.2.3",
          installed: true,
          can_invoke: true,
          mcp_registered: registered,
          status: registered ? "ready" : "needs_mcp",
          detail: "checked",
          recommended_fix: registered ? null : "Click Connect to register Cartridge.",
        },
      ],
      mcp_register_client: () => {
        registered = true;
        return {
          id: "claude",
          label: "Claude Code",
          config_path: "/Users/dev/.claude.json",
          detected: true,
          registered: true,
          shim_ready: true,
          entry_preview: '{"mcpServers":{"cartridge":{}}}',
        };
      },
    });

    expect(await screen.findByText("Needs setup")).toBeTruthy();
    expect(screen.getByText("Click Connect to register Cartridge.")).toBeTruthy();
    press("Connect");
    expect(await screen.findByText(/Writes to \/Users\/dev\/\.claude\.json/)).toBeTruthy();
    expect(page()).toContain('{"mcpServers":{"cartridge":{}}}');
    press("Write config");
    expect(await screen.findByText("Connected")).toBeTruthy();
  });

  it("preserves unhealthy CLI status and recommended fix for already-registered clients", async () => {
    await openPanel({
      mcp_detect_clients: () => [
        {
          id: "claude",
          label: "Claude Code",
          config_path: "/Users/dev/.claude.json",
          detected: true,
          registered: true,
          shim_ready: true,
          entry_preview: '{"mcpServers":{"cartridge":{}}}',
        },
      ],
      mcp_check_cli_agents: () => [
        {
          id: "claude",
          label: "Claude Code",
          executable: "claude",
          executable_path: "/usr/local/bin/claude",
          version: null,
          installed: true,
          can_invoke: false,
          mcp_registered: true,
          status: "permission_denied",
          detail: "EACCES",
          recommended_fix: "chmod +x /usr/local/bin/claude",
        },
      ],
    });

    expect(await screen.findByText("Permission blocked")).toBeTruthy();
    expect(screen.getByText("Configured")).toBeTruthy();
    expect(screen.getByText("chmod +x /usr/local/bin/claude")).toBeTruthy();
    expect(screen.queryByText("Connected")).toBeNull();
  });

  it("is absent in the browser preview, which has no server", () => {
    render(<App client={createPreviewStudioClient()} />);
    expect(screen.queryByRole("button", { name: "Connect MCP…" })).toBeNull();
  });

  it("suppresses Cmd+K command palette while the MCP dialog is open", async () => {
    await openPanel();
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    expect(document.querySelector('[aria-label="Command palette"]')).toBeNull();
  });
});
