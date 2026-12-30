// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { McpAccess } from "../ipc/client";
import type { OutsideAgent } from "../ipc/contracts";
import { ByHand, TerminalAgents } from "./TerminalAgents";

afterEach(cleanup);

const CONNECTION = {
  url: "http://127.0.0.1:4242/mcp",
  manifestPath: "/made-up/mcp-session.json",
  shimPath: "/made-up/mcp-stdio-shim",
};

const found = (
  id: OutsideAgent["id"],
  registration: OutsideAgent["registration"],
  installed = true,
): OutsideAgent => ({ id, installed, registration });

function makeAccess(agents: OutsideAgent[] = [], overrides: Partial<McpAccess> = {}): McpAccess {
  return {
    connection: vi.fn(async () => CONNECTION),
    sessionToken: vi.fn(async () => "made-up-token"),
    outsideAgents: vi.fn(async () => agents),
    connectAgent: vi.fn(async (id) => found(id, "current")),
    ...overrides,
  };
}

const line = async (name: string) =>
  within((await screen.findByText(name, { exact: true })).closest("li") as HTMLElement);

describe("Use Cartridge from your terminal", () => {
  it.each<[OutsideAgent, string | null, boolean]>([
    [found("claude", "current"), "Connected", false],
    [found("claude", "none"), null, true],
    [found("claude", "outdated"), "Needs connecting again", true],
    [found("claude", "disabled"), "Turned off in its settings", true],
    [found("claude", "unreadable"), "Its settings can't be read", false],
    [found("claude", "none", false), "Not found on this computer", false],
  ])("offers Connect only when there is something to do (%o)", async (agent, words, offered) => {
    render(<TerminalAgents access={makeAccess([agent])} />);
    const row = await line("Claude Code");
    if (words) expect(row.getByText(words)).toBeTruthy();
    const button = row.queryByRole("button", { name: "Connect Claude Code" });
    expect(button !== null).toBe(offered);
  });

  it("connects agy on a click and says to restart it", async () => {
    const access = makeAccess([found("claude", "current"), found("agy", "none")]);
    render(<TerminalAgents access={access} />);
    fireEvent.click(await screen.findByRole("button", { name: "Connect agy" }));

    expect(await screen.findByText("Connected. Restart agy to use it.")).toBeTruthy();
    expect(access.connectAgent).toHaveBeenCalledWith("agy");
    expect(screen.queryByRole("button", { name: /^Connect/ })).toBeNull();
  });

  const output = async (name: string) =>
    (await screen.findByText(name, { exact: true })).closest("li")?.querySelector("output");

  it("says Not connected when the helper is missing", async () => {
    const connection = vi.fn(async () => ({ ...CONNECTION, shimPath: null }));
    render(<TerminalAgents access={makeAccess([found("claude", "none")], { connection })} />);
    expect((await line("Claude Code")).getByText("Not connected")).toBeTruthy();
  });

  it("shows it is busy, announces the outcome and keeps the focus in the row", async () => {
    let connected: (agent: OutsideAgent) => void = () => {};
    const connectAgent = vi.fn(
      () =>
        new Promise<OutsideAgent>((resolve) => {
          connected = resolve;
        }),
    );
    render(<TerminalAgents access={makeAccess([found("codex", "none")], { connectAgent })} />);
    // Read out only if the text changes in an <output> that was already there.
    const said = await output("Codex");
    expect(said?.textContent).toBe("");
    const button = screen.getByRole("button", { name: "Connect Codex" });
    button.focus();
    fireEvent.click(button);
    expect(button.getAttribute("aria-busy")).toBe("true");

    connected(found("codex", "current"));
    await waitFor(() => expect(said?.textContent).toContain("Restart Codex to use it."));
    expect(document.activeElement).toBe(said?.closest("li"));
  });

  it("clears the last failure when connecting is tried again", async () => {
    const connectAgent = vi
      .fn()
      .mockRejectedValueOnce({ code: "CONFIG_CHANGED", message: "made up" })
      .mockReturnValue(new Promise(() => {}));
    render(<TerminalAgents access={makeAccess([found("codex", "none")], { connectAgent })} />);
    fireEvent.click(await screen.findByRole("button", { name: "Connect Codex" }));
    await screen.findByRole("alert");

    fireEvent.click(screen.getByRole("button", { name: "Connect Codex" }));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("says why connecting failed and offers it again", async () => {
    const failed = { code: "CONFIG_CHANGED", message: "The settings changed while saving." };
    const connectAgent = vi.fn(async () => Promise.reject(failed));
    render(<TerminalAgents access={makeAccess([found("codex", "none")], { connectAgent })} />);
    fireEvent.click(await screen.findByRole("button", { name: "Connect Codex" }));

    expect((await screen.findByRole("alert")).textContent).toContain("changed while saving");
    expect(screen.getByRole("button", { name: "Connect Codex" })).toBeTruthy();
  });

  it("offers no Connect without the helper, and says it is missing", async () => {
    const connection = vi.fn(async () => ({ ...CONNECTION, shimPath: null }));
    render(<TerminalAgents access={makeAccess([found("agy", "none")], { connection })} />);
    expect(await screen.findByText(/Cartridge's helper is missing/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Connect/ })).toBeNull();
  });

  it("says when the agents can't be checked", async () => {
    const outsideAgents = vi.fn(async () =>
      Promise.reject({ code: "IO_ERROR", message: "The home folder is not set." }),
    );
    render(<TerminalAgents access={makeAccess([], { outsideAgents })} />);
    expect((await screen.findByRole("alert")).textContent).toContain("home folder");
  });
});

describe("Set up by hand", () => {
  const page = () => document.body.textContent ?? "";

  it("gives the address and commands that keep working, and never reads the token", async () => {
    const access = makeAccess();
    render(<ByHand access={access} />);
    await screen.findByText(CONNECTION.url);

    const server = "cartridge -- '/made-up/mcp-stdio-shim' --manifest '/made-up/mcp-session.json'";
    for (const command of ["claude mcp add --scope user", "codex mcp add", "agy mcp add"]) {
      expect(page()).toContain(`${command} ${server}`);
    }
    expect(access.sessionToken).not.toHaveBeenCalled();
    expect(page()).not.toMatch(/Bearer|again each time/);
    expect(page()).not.toContain("cargo build");
  });

  it("says the address is not the way to connect", async () => {
    render(<ByHand access={makeAccess()} />);
    await screen.findByText(CONNECTION.url);
    expect(page()).toContain("changes when Cartridge restarts and needs a key");
    expect(screen.getByRole("button", { name: "Copy address" })).toBeTruthy();
  });

  it("falls back to the PATH and says how to build the helper when it is missing", async () => {
    const connection = vi.fn(async () => ({ ...CONNECTION, shimPath: null }));
    render(<ByHand access={makeAccess([], { connection })} />);
    expect(await screen.findByText("cargo build -p mcp-stdio-shim")).toBeTruthy();
    expect(page()).toContain("codex mcp add cartridge -- mcp-stdio-shim --manifest");
  });

  it.each([
    ["C:\\Program Files\\Cartridge", "C:\\Program Files\\Cartridge"],
    ["\\\\server\\share", "\\\\server\\share"],
    ["C:\\Users\\$dev`s", "C:\\Users\\`$dev``s"],
    ["C:\\Users\\“dev”", "C:\\Users\\`“dev`”"],
  ])("quotes %s for Windows shells", async (dir, quoted) => {
    const connection = vi.fn(async () => ({
      ...CONNECTION,
      manifestPath: `${dir}\\mcp-session.json`,
      shimPath: `${dir}\\mcp-stdio-shim.exe`,
    }));
    render(<ByHand access={makeAccess([], { connection })} />);
    await screen.findByText(CONNECTION.url);
    const command = `codex mcp add cartridge "--" "${quoted}\\mcp-stdio-shim.exe" --manifest "${quoted}\\mcp-session.json"`;
    expect(page()).toContain(command);
  });

  it("escapes a quote in a path for other shells", async () => {
    const connection = vi.fn(async () => ({ ...CONNECTION, manifestPath: "/o'neil/s.json" }));
    render(<ByHand access={makeAccess([], { connection })} />);
    await screen.findByText(CONNECTION.url);
    expect(page()).toContain("--manifest '/o'\\''neil/s.json'");
  });

  it("says when the server can't be reached", async () => {
    const connection = vi.fn(async () => Promise.reject({ code: "INTERNAL", message: "no" }));
    render(<ByHand access={makeAccess([], { connection })} />);
    expect((await screen.findByRole("alert")).textContent).toContain("can't be reached");
  });
});
