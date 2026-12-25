import { vi } from "vitest";

/** Gives the map a space to fill, as jsdom has no layout. Undo it with `vi.restoreAllMocks`. */
export function stubStageSize(width: number, height: number) {
  const read = (size: number) =>
    function (this: Element) {
      return this.classList.contains("crt-map-stage") ? size : 0;
    };
  vi.spyOn(Element.prototype, "clientWidth", "get").mockImplementation(read(width));
  vi.spyOn(Element.prototype, "clientHeight", "get").mockImplementation(read(height));
}
