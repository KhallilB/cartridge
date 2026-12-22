// @vitest-environment jsdom
import { render } from "@testing-library/react";
import { act, useRef } from "react";
import { expect, it } from "vitest";
import { useExit } from "./useExit";

function Panel({ open, closing }: { open: boolean; closing: Promise<unknown> }) {
  const ref = useRef<HTMLDivElement>(null);
  const present = useExit(open, ref);
  const attach = (el: HTMLDivElement | null) => {
    ref.current = el;
    if (el) Object.assign(el, { getAnimations: () => [{ finished: closing }] });
  };
  return present ? <div ref={attach}>panel</div> : null;
}

function deferred() {
  let resolve = () => {};
  const promise = new Promise<void>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

it("stays on screen until its closing transition ends", async () => {
  const { promise, resolve } = deferred();
  const view = render(<Panel open closing={promise} />);
  view.rerender(<Panel open={false} closing={promise} />);
  expect(view.queryByText("panel")).toBeTruthy();
  await act(async () => resolve());
  expect(view.queryByText("panel")).toBeNull();
});

it("stays when it is opened again halfway through closing", async () => {
  const { promise, resolve } = deferred();
  const view = render(<Panel open closing={promise} />);
  view.rerender(<Panel open={false} closing={promise} />);
  view.rerender(<Panel open closing={promise} />);
  await act(async () => resolve());
  expect(view.queryByText("panel")).toBeTruthy();
});
