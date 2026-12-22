// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Milestone } from "./Milestone";

afterEach(cleanup);

const button = (name: string) => screen.getByRole("button", { name });

describe("Milestone", () => {
  it.each([
    ["loads", async () => {}],
    ["fails to load", () => Promise.reject(new Error("no game"))],
  ])("frees the load button once the version %s", async (_, answer) => {
    let finish = () => {};
    const gate = new Promise<void>((resolve) => {
      finish = resolve;
    });
    render(<Milestone label="v1" busy={false} onLoadLatest={() => gate.then(answer)} />);
    fireEvent.click(button("Load this version"));
    const loading = () => button("Load this version").getAttribute("aria-busy") === "true";
    expect(loading()).toBe(true);
    finish();
    await waitFor(() => expect(loading()).toBe(false));
  });

  it("keeps the typed checkpoint name until it is saved", async () => {
    const save = vi.fn(async (_name: string) => false);
    render(<Milestone label="v1" busy={false} onSaveCheckpoint={save} />);
    fireEvent.click(button("Save checkpoint"));
    const field = screen.getByRole<HTMLInputElement>("textbox", { name: "Checkpoint name" });
    fireEvent.change(field, { target: { value: " Before the boss " } });
    fireEvent.click(button("Save"));
    await waitFor(() => expect(save).toHaveBeenCalledWith("Before the boss"));
    expect(field.value).toBe(" Before the boss ");

    save.mockResolvedValue(true);
    fireEvent.click(button("Save"));
    await waitFor(() => expect(screen.queryByRole("textbox")).toBeNull());
  });
});
