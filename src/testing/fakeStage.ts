import { vi } from "vitest";

/** Gives the map a space to fill, as jsdom has no layout. Undo it with `vi.restoreAllMocks`. */
export function stubStageSize(width: number, height: number, [across, down] = [0, 0]) {
  const read = (size: number, body: number) =>
    function (this: Element) {
      if (this.classList.contains("crt-map-body")) return body;
      return this.classList.contains("crt-map-stage") ? size : 0;
    };
  vi.spyOn(Element.prototype, "clientWidth", "get").mockImplementation(read(width, across));
  vi.spyOn(Element.prototype, "clientHeight", "get").mockImplementation(read(height, down));
}
