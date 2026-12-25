import { type EntityRecord, type FieldValue, parseEntityGetResponse } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import type { ParseResult } from "../ipc/types";

const [METATILE_PX, TILE_PX] = [16, 8];
export { METATILE_PX, TILE_PX };
const [BYTES_PER_TILE, BYTES_PER_METATILE, BYTES_PER_PALETTE] = [32, 16, 64];
export const MAX_MAP_TILES = 65_536;
const MAX_MAP_DIM = 512;

export interface DecodedMap {
  readonly id: string;
  readonly width: number;
  readonly height: number;
  readonly metatileGrid: readonly number[];
  readonly primaryTiles: readonly number[];
  readonly secondaryTiles: readonly number[];
  readonly primaryMetatiles: readonly number[];
  readonly secondaryMetatiles: readonly number[];
  readonly palettesRgba: readonly number[];
  readonly objectEventCount: number;
}

export interface DecodedMapImage {
  readonly widthPx: number;
  readonly heightPx: number;
  readonly pixels: Uint8ClampedArray;
}

const ok = <T>(value: T): ParseResult<T> => ({ ok: true, value });
const fail = (error: string): ParseResult<never> => ({ ok: false, error });
const readNum = (f: Readonly<Record<string, FieldValue>>, k: string) =>
  typeof f[k]?.value === "number" ? f[k].value : null;
const readBytes = (f: Readonly<Record<string, FieldValue>>, k: string) =>
  f[k]?.kind === "bytes" ? f[k].value : null;
export function parseMapRecord(record: EntityRecord): ParseResult<DecodedMap> {
  if (record.schema_id !== "maps") return fail("expected maps schema record");
  const f = record.fields;
  const [width, height] = [readNum(f, "width"), readNum(f, "height")];
  if (
    !width ||
    !height ||
    width > MAX_MAP_DIM ||
    height > MAX_MAP_DIM ||
    width * height > MAX_MAP_TILES
  )
    return fail("invalid map dimensions");
  const metatileGrid = readBytes(f, "metatile_grid");
  const primaryTiles = readBytes(f, "primary_tiles");
  const secondaryTiles = readBytes(f, "secondary_tiles") ?? [];
  const primaryMetatiles = readBytes(f, "primary_metatiles");
  const secondaryMetatiles = readBytes(f, "secondary_metatiles") ?? [];
  const palettesRgba = readBytes(f, "palettes_rgba");
  if (!metatileGrid || !primaryTiles || !primaryMetatiles || !palettesRgba)
    return fail("missing required map tile or palette fields");
  return ok({
    id: record.id,
    width,
    height,
    metatileGrid,
    primaryTiles,
    secondaryTiles,
    primaryMetatiles,
    secondaryMetatiles,
    palettesRgba,
    objectEventCount: readNum(f, "object_event_count") ?? 0,
  });
}

function u16At(bytes: readonly number[], offset: number): number {
  return (bytes[offset] ?? 0) | ((bytes[offset + 1] ?? 0) << 8);
}

function drawTile(
  map: DecodedMap,
  pixels: Uint8ClampedArray,
  widthPx: number,
  dstX: number,
  dstY: number,
  entry: number,
): void {
  const tileId = entry & 0x03ff;
  const hFlip = (entry & 0x0400) !== 0;
  const vFlip = (entry & 0x0800) !== 0;
  const palIdx = (entry >> 12) & 0x0f;
  const palBase = palIdx * BYTES_PER_PALETTE;
  if (palBase + BYTES_PER_PALETTE > map.palettesRgba.length) return;

  const primaryTileCount = Math.floor(map.primaryTiles.length / BYTES_PER_TILE);
  const tiles = tileId < primaryTileCount ? map.primaryTiles : map.secondaryTiles;
  const localTile = tileId < primaryTileCount ? tileId : tileId - primaryTileCount;
  const tileBase = localTile * BYTES_PER_TILE;
  if (tileBase + BYTES_PER_TILE > tiles.length) return;

  for (let ty = 0; ty < TILE_PX; ty++) {
    const sy = vFlip ? TILE_PX - 1 - ty : ty;
    for (let tx = 0; tx < TILE_PX; tx++) {
      const sx = hFlip ? TILE_PX - 1 - tx : tx;
      const packed = tiles[tileBase + sy * 4 + (sx >> 1)] ?? 0;
      const colorIdx = (sx & 1) === 0 ? packed & 0x0f : (packed >> 4) & 0x0f;
      if (colorIdx === 0) continue;
      const src = palBase + colorIdx * 4;
      const alpha = map.palettesRgba[src + 3] ?? 0;
      if (alpha === 0) continue;
      const dst = ((dstY + ty) * widthPx + (dstX + tx)) * 4;
      pixels[dst] = map.palettesRgba[src] ?? 0;
      pixels[dst + 1] = map.palettesRgba[src + 1] ?? 0;
      pixels[dst + 2] = map.palettesRgba[src + 2] ?? 0;
      pixels[dst + 3] = alpha;
    }
  }
}

export function decodeMapRgba(map: DecodedMap): ParseResult<DecodedMapImage> {
  const expectedGridBytes = map.width * map.height * 2;
  if (map.metatileGrid.length < expectedGridBytes) {
    return fail("metatile grid is truncated");
  }
  const widthPx = map.width * METATILE_PX;
  const heightPx = map.height * METATILE_PX;
  const pixels = new Uint8ClampedArray(widthPx * heightPx * 4);

  const primaryMetaCount = Math.floor(map.primaryMetatiles.length / BYTES_PER_METATILE);
  for (let my = 0; my < map.height; my++) {
    for (let mx = 0; mx < map.width; mx++) {
      const metaId = u16At(map.metatileGrid, (my * map.width + mx) * 2) & 0x03ff;
      const table = metaId < primaryMetaCount ? map.primaryMetatiles : map.secondaryMetatiles;
      const localMeta = metaId < primaryMetaCount ? metaId : metaId - primaryMetaCount;
      const base = localMeta * BYTES_PER_METATILE;
      if (base + BYTES_PER_METATILE > table.length) continue;

      const ox = mx * METATILE_PX;
      const oy = my * METATILE_PX;
      // Draw bottom layer (slots 0..3) then top layer (slots 4..7) TL/TR/BL/BR.
      for (let slot = 0; slot < 8; slot++) {
        const q = slot & 3;
        drawTile(
          map,
          pixels,
          widthPx,
          ox + (q & 1) * TILE_PX,
          oy + (q >> 1) * TILE_PX,
          u16At(table, base + slot * 2),
        );
      }
    }
  }
  return ok({ widthPx, heightPx, pixels });
}

/** One version of a map's art, ready to draw. */
export async function readMapArt(
  client: StudioClient,
  projectId: string,
  mapId: string,
  rev: number,
): Promise<DecodedMapImage> {
  const params = { project_id: projectId, schema_id: "maps", entity_id: mapId, rev };
  const parsed = parseEntityGetResponse(await client.invokeCommand("entity_get", params));
  if (!parsed.ok) throw new Error(parsed.error);
  const { project_id, rev: readRev, record } = parsed.value;
  if (project_id !== projectId || readRev !== rev || record.id !== mapId)
    throw new Error("The answer was for a different map");
  const map = parseMapRecord(record);
  if (!map.ok) throw new Error(map.error);
  const image = decodeMapRgba(map.value);
  if (!image.ok) throw new Error(image.error);
  return image.value;
}
