/// <reference types="vite/client" />
import { expect, it } from "vitest";
import css from "./chat.css?raw";

// Nothing here lays anything out, so this only keeps what was seen to work in a browser.
it("lets a long notice scroll in half of the chat, with the message box in sight", () => {
  const rule = (selector: string) => css.split(`\n${selector} {`)[1]?.split("}")[0] ?? "";
  const notice = rule('.crt-chat-foot > [role="alert"]');
  expect(notice).toMatch(/max-height: 50cqh;/);
  expect(notice).toMatch(/min-height: 0;/);
  // The conversation gives way first, so some of the notice can be read.
  expect(rule(".crt-chat-scroll")).toMatch(/flex: 1 3 3lh;/);
  expect(notice).toMatch(/overflow-y: auto;/);
  expect(notice).toMatch(/align-items: safe center;/);
  expect(rule(".crt-chat-foot > .crt-composer")).toMatch(/flex: none;/);
  expect(rule(".crt-chat-pane")).toMatch(/container-type: size;/);
});

it("keeps the starters in one row that scrolls, and cuts a long one short", () => {
  const rule = (selector: string) => css.split(`\n${selector} {`)[1]?.split("}")[0] ?? "";
  const row = rule(".crt-chat-starters");
  expect(row).toMatch(/overflow-x: auto;/);
  expect(row).not.toMatch(/flex-wrap/);
  expect(rule(".crt-chat-starters > .kb-button")).toMatch(/flex: none;/);
  expect(rule(".crt-chat-starters > .kb-button span")).toMatch(/white-space: nowrap;/);
});
