import { vi } from "vitest";
import type { StudioClient } from "../ipc/client";

/** jsdom has neither, so pictures could not be read or drawn. */
export function stubDrawing() {
  vi.stubGlobal(
    "ImageData",
    class {
      constructor(
        readonly data: Uint8ClampedArray,
        readonly width: number,
        readonly height: number,
      ) {}
    },
  );
  const putImageData = vi.fn();
  // Any other drawing call, such as the controller's, does nothing.
  const context = new Proxy({ putImageData } as object, {
    get: (known, name) => Reflect.get(known, name) ?? (() => {}),
  });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(
    (kind: string) => (kind === "2d" ? context : null) as never,
  );
  return putImageData;
}

/** A reply with a picture one dot high and `widths[i]` wide for each id. 0 means it can't be read. */
export function pictureReply(widths: readonly number[]): ArrayBuffer {
  const bytes = widths.flatMap((width) => {
    const dots = Array.from({ length: width }, () => [width, 0, 0, 255]).flat();
    return [width, 0, width && 1, 0, ...dots];
  });
  return new Uint8Array(bytes).buffer;
}

/** A client that only has pictures. */
export function pictureClient(widthOf: (id: number, rev: number) => number) {
  const pictures = vi.fn<NonNullable<StudioClient["pictures"]>>(async ({ ids, rev }) =>
    pictureReply(ids.map((id) => widthOf(id, rev))),
  );
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: async () => null,
    pictures,
  };
  return { client, pictures };
}
