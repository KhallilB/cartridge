// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { CapabilityDescriptor } from "../ipc/contracts";
import { HexDiffView, type WorkspaceTab } from "./HexDiffView";

afterEach(cleanup);

const CAPABILITIES: readonly CapabilityDescriptor[] = [
  { kind: "hex_inspect", available: true, reason: null },
];

type Params = Record<string, unknown>;

const region = (p: Params) => ({
  ...p,
  bytes: Array.from({ length: Number(p.len) }, (_, i) => (Number(p.offset) / 1024 + i) & 0xff),
});

function setup(options: {
  tab: WorkspaceTab;
  headRev?: number;
  romSize?: number;
  capabilities?: readonly CapabilityDescriptor[];
  respond?: (name: string, params: Params) => unknown;
}) {
  const invokeCommand = vi.fn(async (name: string, params: Params) =>
    (options.respond ?? ((_: string, p: Params) => region(p)))(name, params),
  );
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand,
    subscribeStudioEvents: () => () => {},
  };
  const onTabChange = vi.fn();
  const view = (tab: WorkspaceTab, headRev = options.headRev ?? 0) => (
    <HexDiffView
      client={client}
      projectId="p-1"
      headRev={headRev}
      romSize={options.romSize ?? 2500}
      capabilities={options.capabilities ?? CAPABILITIES}
      tab={tab}
      onTabChange={onTabChange}
      inspector={<input aria-label="Unsaved field" />}
    />
  );
  const { rerender } = render(view(options.tab));
  const show = (tab: WorkspaceTab, headRev?: number) => rerender(view(tab, headRev));
  const params = () => invokeCommand.mock.calls.map(([, p]) => p);
  return { onTabChange, show, params };
}

const button = (name: string | RegExp) => screen.getByRole("button", { name });

describe("Bytes tab", () => {
  it("pages through the ROM in bounded reads and stops at its end", async () => {
    const { params } = setup({ tab: "bytes", headRev: 4 });
    expect(await screen.findByText("0x00000000")).toBeTruthy();
    expect(params()).toEqual([{ project_id: "p-1", rev: 4, offset: 0, len: 1024 }]);

    fireEvent.click(button("Next page"));
    expect(await screen.findByText("0x00000400")).toBeTruthy();
    fireEvent.click(button("Next page"));
    expect(await screen.findByText("0x00000800")).toBeTruthy();
    expect(params()[2]).toEqual({ project_id: "p-1", rev: 4, offset: 2048, len: 452 });
    expect(button("Next page").hasAttribute("disabled")).toBe(true);

    fireEvent.click(button("Previous page"));
    expect(await screen.findByText("0x00000400")).toBeTruthy();
  });

  it("goes to a typed offset and explains one it can't use", async () => {
    const { params } = setup({ tab: "bytes" });
    await screen.findByText("0x00000000");
    const input = screen.getByLabelText("Go to offset");
    const go = (value: string) => {
      fireEvent.change(input, { target: { value } });
      fireEvent.submit(input);
    };
    go("0x5F8");
    expect(await screen.findByText("0x000005F0")).toBeTruthy();

    go("zz");
    expect(await screen.findByText(/hex offset/i)).toBeTruthy();
    go("9C4");
    expect(await screen.findByText(/ends at 0x000009C3/)).toBeTruthy();
    expect(params()).toHaveLength(2);
  });

  it("ignores a slow page that arrives after a newer one", async () => {
    const waiting: (() => void)[] = [];
    setup({
      tab: "bytes",
      respond: (_name, p) =>
        p.offset === 0
          ? new Promise((resolve) => waiting.push(() => resolve(region(p))))
          : region(p),
    });
    fireEvent.click(button("Next page"));
    expect(await screen.findByText("0x00000400")).toBeTruthy();
    for (const finish of waiting) finish();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(screen.queryByText("0x00000000")).toBeNull();
    expect(screen.getByText("0x00000400")).toBeTruthy();
  });

  it("labels bytes with the revision they came from while a newer one loads", async () => {
    const { show } = setup({
      tab: "bytes",
      headRev: 4,
      respond: (_name, p) => (p.rev === 4 ? region(p) : new Promise(() => {})),
    });
    expect(await screen.findByText(/^r4, 1024 bytes/)).toBeTruthy();
    show("bytes", 5);
    expect(screen.getByText(/^r4, 1024 bytes/)).toBeTruthy();
  });

  it("shows why bytes can't be read", async () => {
    setup({
      tab: "bytes",
      respond: () => {
        throw { code: "INTERNAL", message: "blob missing" };
      },
    });
    expect((await screen.findByRole("alert")).textContent).toContain("blob missing");
  });

  it("gives the runtime's reason when the capability is off, without reading", () => {
    const { params } = setup({
      tab: "bytes",
      capabilities: [{ kind: "hex_inspect", available: false, reason: "not a GBA image" }],
    });
    expect(screen.getByText(/not a GBA image/)).toBeTruthy();
    expect(params()).toHaveLength(0);
  });
});

describe("Inspector tab", () => {
  it("keeps unsaved inspector edits while another tab is open", () => {
    const { show } = setup({ tab: "inspector" });
    const field = () => screen.getByLabelText<HTMLInputElement>("Unsaved field");
    fireEvent.change(field(), { target: { value: "draft" } });
    show("bytes");
    show("inspector");
    expect(field().value).toBe("draft");
  });
});
