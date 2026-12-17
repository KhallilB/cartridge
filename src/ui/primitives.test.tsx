// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  Badge,
  Button,
  EmptyState,
  KbdHint,
  PanelHeader,
  SectionCard,
  Toolbar,
} from "./primitives";

afterEach(() => {
  cleanup();
});

describe("accessible UI primitives", () => {
  it("renders Button as native button type='button' by default and forwards props", () => {
    const onClick = vi.fn();
    render(
      <Button variant="primary" size="sm" aria-pressed={true} onClick={onClick}>
        Apply Patch
      </Button>,
    );

    const button = screen.getByRole("button", { name: "Apply Patch" });
    expect(button.getAttribute("type")).toBe("button");
    expect(button.getAttribute("aria-pressed")).toBe("true");
    expect(button.className).toContain("ui-btn--primary");
    expect(button.className).toContain("ui-btn--sm");

    fireEvent.click(button);
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it("renders Toolbar with role='toolbar' and accessible aria-label", () => {
    render(
      <Toolbar aria-label="Editor controls">
        <Button>Undo</Button>
        <Button>Redo</Button>
      </Toolbar>,
    );

    const toolbar = screen.getByRole("toolbar", { name: "Editor controls" });
    expect(toolbar.querySelectorAll("button")).toHaveLength(2);
  });

  it("renders Badge with non-color-only status glyph and explicit text label", () => {
    const { container } = render(
      <div>
        <Badge tone="ok" data-testid="badge-ok">
          LIVE · seq 4
        </Badge>
        <Badge tone="warn" data-testid="badge-warn">
          OFF rom_write
        </Badge>
        <Badge tone="err" data-testid="badge-err">
          ERR: TIMEOUT
        </Badge>
        <Badge tone="neutral" data-testid="badge-neutral">
          Layer 1
        </Badge>
      </div>,
    );

    expect(screen.getByText("LIVE · seq 4")).toBeTruthy();
    expect(screen.getByText("OFF rom_write")).toBeTruthy();
    expect(screen.getByText("ERR: TIMEOUT")).toBeTruthy();
    expect(screen.getByText("Layer 1")).toBeTruthy();

    const okGlyph = screen.getByTestId("badge-ok").querySelector("[aria-hidden='true']");
    const warnGlyph = screen.getByTestId("badge-warn").querySelector("[aria-hidden='true']");
    const errGlyph = screen.getByTestId("badge-err").querySelector("[aria-hidden='true']");
    expect(okGlyph?.textContent?.trim().length).toBeGreaterThan(0);
    expect(warnGlyph?.textContent?.trim().length).toBeGreaterThan(0);
    expect(errGlyph?.textContent?.trim().length).toBeGreaterThan(0);
    expect(okGlyph?.textContent).not.toBe(warnGlyph?.textContent);
    expect(warnGlyph?.textContent).not.toBe(errGlyph?.textContent);
    expect(container.querySelector("[data-testid='badge-ok']")?.className).toContain(
      "ui-badge--ok",
    );
  });

  it("renders PanelHeader with title and trailing telemetry slot", () => {
    render(<PanelHeader title="Explorer" trailing={<span>3 schemas</span>} />);

    expect(screen.getByText("Explorer")).toBeTruthy();
    expect(screen.getByText("3 schemas")).toBeTruthy();
  });

  it("renders EmptyState with message, optional hint, and optional action", () => {
    render(
      <EmptyState
        message="No project open."
        hint="Open a workspace to inspect schemas."
        action={<Button>Open</Button>}
      />,
    );

    expect(screen.getByText("No project open.")).toBeTruthy();
    expect(screen.getByText("Open a workspace to inspect schemas.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Open" })).toBeTruthy();
  });

  it("renders KbdHint as semantic <kbd> and SectionCard as semantic <section>", () => {
    const { container } = render(
      <SectionCard title="Entity Metadata" variant="elevated" trailing={<KbdHint>⌘K</KbdHint>}>
        <p>Schema details</p>
      </SectionCard>,
    );

    const kbd = container.querySelector("kbd");
    expect(kbd?.textContent).toBe("⌘K");
    const section = container.querySelector("section");
    expect(section?.className).toContain("ui-section-card--elevated");
    expect(screen.getByText("Entity Metadata")).toBeTruthy();
    expect(screen.getByText("Schema details")).toBeTruthy();
  });
});
