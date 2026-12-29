// @vitest-environment jsdom
/// <reference types="vite/client" />
import { Button, Dialog } from "@kb.ui/react";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import dialogCss from "./dialog.css?raw";
import tokensCss from "./tokens.css?raw";

const sheet = document.createElement("style");

afterEach(() => {
  cleanup();
  sheet.remove();
});

// Nothing here lays anything out, so this keeps what was seen to work in a browser.
it("scrolls only a dialog's body, so its title and actions stay in sight", () => {
  expect(tokensCss).toContain('@import "./dialog.css";');
  sheet.textContent = dialogCss;
  document.head.append(sheet);
  render(
    <Dialog open>
      <Dialog.Content title="A made-up title">
        <Dialog.Body>Long text</Dialog.Body>
        <Dialog.Actions>
          <Button>Done</Button>
        </Dialog.Actions>
      </Dialog.Content>
    </Dialog>,
  );
  const popup = screen.getByRole("dialog");
  const body = screen.getByText("Long text");
  expect(getComputedStyle(popup)).toMatchObject({ display: "flex", flexDirection: "column" });
  expect(getComputedStyle(body)).toMatchObject({
    flexShrink: "1",
    minHeight: "0px",
    overflow: "auto",
    position: "relative",
  });
  const others = [...popup.children].filter((part) => part !== body);
  expect(others.some((part) => part.contains(screen.getByText("A made-up title")))).toBe(true);
  expect(others.some((part) => part.contains(screen.getByText("Done")))).toBe(true);
  for (const part of others) expect(getComputedStyle(part).flexShrink).toBe("0");
});
