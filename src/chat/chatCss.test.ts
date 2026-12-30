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

it("caps points and textarea by chat height and keeps the composer unclipped in short floating chat", () => {
  const rule = (selector: string) => css.split(`\n${selector} {`).at(-1)?.split("}")[0] ?? "";
  expect(rule(".crt-chat-foot")).toMatch(/flex: none;/);
  expect(rule('.crt-chat-foot:has(> [role="alert"])')).toMatch(/flex: 0 1 auto;/);
  expect(rule('.crt-composer-bar[data-points="true"] > .crt-attachments')).toMatch(
    /max-height: min\(104px, \d+cqh\);/,
  );
  expect(rule(".crt-composer .kb-textarea-control")).toMatch(
    /max-block-size: min\(40vh, \d+cqh\);/,
  );
});

it("cuts a long agent and model name short, so that Send stays in sight", () => {
  const rule = (selector: string) => css.split(`\n${selector} {`)[1]?.split("}")[0] ?? "";
  const trigger = rule(".crt-composer-bar > .crt-agent-trigger");
  expect(trigger).toMatch(/flex: 0 1 auto;/);
  expect(trigger).toMatch(/min-width: 0;/);
});

it("keeps the agent picker one height, so that only its list gives way and scrolls", () => {
  const rule = (selector: string) => css.split(`\n${selector} {`)[1]?.split("}")[0] ?? "";
  const picker = rule(".crt-agent-picker");
  expect(picker).toMatch(/--kb-popover-width: 340px;/);
  // The fallback counts before the popup is placed, when the model in use is brought into view.
  expect(picker).toMatch(/[^-]block-size: min\(var\(--available-height, 100vh\), \d+px\);/);
  const list = rule(".crt-agent-picker > .kb-popover-body");
  expect(list).toMatch(/flex: 1 1 0;/);
  // Three rows. Below this the whole picker scrolls instead.
  expect(list).toMatch(/min-block-size: 108px;/);
});

it("lets what is said about a model wrap, so that its name stays readable", () => {
  const about = css.split('\n.crt-agent-picker [role="option"] > .wb-palette-meta {')[1];
  expect(about?.split("}")[0]).toMatch(/flex: 0 1 auto;\s+max-width: \d+%;/);
});

it("outlines the active model where the system picks the colours", () => {
  const forced = css.split("\n@media (forced-colors: active) {")[1]?.split("\n}")[0] ?? "";
  expect(forced).toMatch(
    /\.crt-agent-picker \[role="option"\]\[data-active\] \{\s+outline: 2px solid Highlight;/,
  );
});

it("keeps room for two plan limits, so that no row moves when they arrive", () => {
  const rule = (selector: string) => css.split(`\n${selector} {`)[1]?.split("}")[0] ?? "";
  // A heading and two limits, each a line of words over its bar.
  expect(rule(".crt-usage-plan[data-room]")).toMatch(/min-block-size: calc\(3lh \+ 16px\);/);
  expect(rule(".crt-usage .kb-progress")).toMatch(/--kb-progress-height: 4px;\s+gap: 2px;/);
  // At a narrow width kb.ui makes every button a finger's size, which costs the list a row.
  const fine = css.split("\n@media (pointer: fine) {")[1]?.split("\n}")[0] ?? "";
  expect(fine).toMatch(/\.kb-popover-footer > \.kb-button\)[^}]+--kb-button-touch-min: 28px;/);
  // A long name and its numbers take a second line instead of spilling out.
  expect(rule(".crt-usage .kb-progress-head")).toMatch(/flex-wrap: wrap;/);
});

it("titles the usage parts like the effort row, and gives a tall window more room", () => {
  const rule = (selector: string) => css.split(`\n${selector} {`)[1]?.split("}")[0] ?? "";
  expect(rule(".crt-usage .crt-usage-title")).toMatch(
    /color: var\(--kb-color-fg\);\s+font-size: var\(--kb-text-small-size\);\s+font-weight: var\(--kb-font-weight-strong\);/,
  );
  const tall = css.split("\n@media (height >= 720px) {")[1]?.split("\n}")[0] ?? "";
  // Each bar sits nearer the name above it than the one below.
  expect(tall).toMatch(
    /\.kb-progress \+ \.kb-progress,\s+\.crt-usage-plan \+ \* \{\s+margin-top: 8px;/,
  );
  expect(tall).toMatch(/\.crt-usage-plan\[data-room\] \{\s+min-block-size: calc\(3lh \+ 24px\);/);
  // The list keeps its rows, as the picker may be taller here.
  expect(tall).toMatch(/block-size: min\(var\(--available-height, 100vh\), 600px\);/);
});
