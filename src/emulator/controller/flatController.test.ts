import { describe, expect, it } from "vitest";
import { drawFlatController, schemeInk } from "./flatController";
import { createControllerMotion } from "./motion";

/** The line styles used for shapes filled with `fill`. */
function outlines(motion: ReturnType<typeof createControllerMotion>, fill: string) {
  const styles: string[] = [];
  let dashed = false;
  const known = {
    setLineDash: (dash: number[]) => {
      dashed = dash.length > 0;
    },
  };
  const g: object = new Proxy(known as Record<string, unknown>, {
    get: (own, name: string) => {
      if (name === "stroke") return () => styles.push(`${own.fillStyle} ${dashed}`);
      return own[name] ?? (() => {});
    },
  });
  const canvas = { width: 400, height: 180, getContext: () => g } as unknown as HTMLCanvasElement;
  drawFlatController(canvas, motion.pose(), { ...schemeInk("set", "film"), shell: "clear" });
  return styles.filter((style) => style === fill).length;
}

describe("flat picture of the sheets", () => {
  it("dashes clear sheets and draws a filled one solid, so colour is not the only sign", () => {
    const motion = createControllerMotion("agent");
    const solid = outlines(motion, "set false");
    expect(outlines(motion, "clear true")).toBe(0);
    motion.showWork({ reads: 2, waiting: false, taken: 0 });
    for (let i = 0; i < 90; i++) motion.advance(1 / 60, false);
    expect(outlines(motion, "clear true")).toBe(2);

    motion.showWork({ reads: 0, waiting: false, taken: 1 });
    for (let i = 0; i < 16; i++) motion.advance(1 / 60, false);
    expect(outlines(motion, "clear true")).toBe(0);
    expect(outlines(motion, "set false")).toBeGreaterThan(solid);
  });
});
