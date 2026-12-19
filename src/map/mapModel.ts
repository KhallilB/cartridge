import type { EntityRecord, FieldValue } from "../inspector/model";
import type { ParseResult } from "../ipc/types";

export const METATILE_PX = 16;
export const TILE_PX = 8;
const BYTES_PER_TILE = 32;
const BYTES_PER_METATILE = 16;
const BYTES_PER_PALETTE = 64;
export const MAX_MAP_TILES = 65_536;
const MAX_MAP_DIM = 512;
const MAX_EVENT_PAGES = 20;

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

export interface MapEventMarker {
  readonly id: string;
  readonly mapId: string;
  readonly localId: number;
  readonly graphicsId: number;
  readonly x: number;
  readonly y: number;
  readonly trainerType: number;
  readonly trainerRange: number;
  readonly scriptPtr: number;
  readonly scriptOffset: number;
  readonly linkedTrainerId: string | null;
  readonly linkedTrainerSchema: string | null;
}

const ok = <T>(value: T): ParseResult<T> => ({ ok: true, value });
const fail = (error: string): ParseResult<never> => ({ ok: false, error });

function readNum(fields: Readonly<Record<string, FieldValue>>, key: string): number | null {
  const f = fields[key];
  return f && typeof f.value === "number" ? f.value : null;
}

function readBytes(fields: Readonly<Record<string, FieldValue>>, key: string) {
  const f = fields[key];
  return f?.kind === "bytes" ? f.value : null;
}

function readText(fields: Readonly<Record<string, FieldValue>>, key: string) {
  const f = fields[key];
  return f?.kind === "text" ? f.value : null;
}

export function parseMapRecord(record: EntityRecord): ParseResult<DecodedMap> {
  if (record.schema_id !== "maps") return fail("expected maps schema record");
  const f = record.fields;
  const [width, height] = [readNum(f, "width"), readNum(f, "height")];
  const invalidDim =
    !width ||
    !height ||
    width > MAX_MAP_DIM ||
    height > MAX_MAP_DIM ||
    width * height > MAX_MAP_TILES;
  if (invalidDim) return fail("invalid map dimensions");
  const metatileGrid = readBytes(f, "metatile_grid");
  const primaryTiles = readBytes(f, "primary_tiles");
  const secondaryTiles = readBytes(f, "secondary_tiles") ?? [];
  const primaryMetatiles = readBytes(f, "primary_metatiles");
  const secondaryMetatiles = readBytes(f, "secondary_metatiles") ?? [];
  const palettesRgba = readBytes(f, "palettes_rgba");
  if (!metatileGrid || !primaryTiles || !primaryMetatiles || !palettesRgba) {
    return fail("missing required map tile or palette fields");
  }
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

export function parseMapEventRecord(record: EntityRecord): ParseResult<MapEventMarker> {
  if (record.schema_id !== "map_events") return fail("expected map_events schema record");
  const f = record.fields;
  const mapId = readText(f, "map_id");
  const localId = readNum(f, "local_id");
  const x = readNum(f, "x");
  const y = readNum(f, "y");
  if (!mapId || localId === null || x === null || y === null) {
    return fail("missing required map event fields");
  }
  const raw = (k: string) => readText(f, k) ?? "";
  const linkedTrainerId = raw("linked_trainer_id") || null;
  const linkedTrainerSchema = linkedTrainerId ? raw("linked_trainer_schema") || null : null;
  return ok({
    id: record.id,
    mapId,
    localId,
    graphicsId: readNum(f, "graphics_id") ?? 0,
    x,
    y,
    trainerType: readNum(f, "trainer_type") ?? 0,
    trainerRange: readNum(f, "trainer_range") ?? 0,
    scriptPtr: readNum(f, "script_ptr") ?? 0,
    scriptOffset: readNum(f, "script_offset") ?? 0,
    linkedTrainerId,
    linkedTrainerSchema,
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

export function hitTestMapEvent(
  events: readonly MapEventMarker[],
  canvasX: number,
  canvasY: number,
  scale: number,
): MapEventMarker | null {
  if (scale <= 0) return null;
  const px = canvasX / scale;
  const py = canvasY / scale;
  for (let i = events.length - 1; i >= 0; i--) {
    const ev = events[i];
    if (!ev) continue;
    const x0 = ev.x * METATILE_PX;
    const y0 = ev.y * METATILE_PX;
    if (px >= x0 && px < x0 + METATILE_PX && py >= y0 && py < y0 + METATILE_PX) {
      return ev;
    }
  }
  return null;
}

export function formatScriptRef(offset: number, ptr: number): string {
  if (offset === 0 && ptr === 0) return "None";
  const hex = (n: number) => `0x${(n >>> 0).toString(16).toUpperCase().padStart(8, "0")}`;
  return `${hex(offset)} (${hex(ptr)})`;
}

export interface MapSnapshot {
  readonly map: DecodedMap;
  readonly events: readonly MapEventMarker[];
}

export async function loadMapSnapshot(
  invokeCommand: (name: string, params: Record<string, unknown>) => Promise<unknown>,
  parseGet: (raw: unknown) => ParseResult<{
    readonly project_id: string;
    readonly rev: number;
    readonly record: EntityRecord;
  }>,
  parseSearch: (raw: unknown) => ParseResult<{
    readonly items: readonly { readonly id: string }[];
    readonly truncated: boolean;
    readonly next_offset: number | null;
  }>,
  projectId: string,
  mapId: string,
  rev: number,
): Promise<MapSnapshot> {
  const rawMap = await invokeCommand("entity_get", {
    project_id: projectId,
    schema_id: "maps",
    entity_id: mapId,
    rev,
  });
  const parsedMapRes = parseGet(rawMap);
  if (!parsedMapRes.ok) throw new Error(parsedMapRes.error);
  const p = parsedMapRes.value;
  if (p.project_id !== projectId || p.rev !== rev || p.record.id !== mapId) {
    throw new Error("Map response mismatch");
  }
  const mapRes = parseMapRecord(p.record);
  if (!mapRes.ok) throw new Error(mapRes.error);

  const prefix = `${mapId}:`;
  const matching: string[] = [];
  for (let page = 0, offset = 0; page < MAX_EVENT_PAGES; page++) {
    const raw = await invokeCommand("entity_search", {
      project_id: projectId,
      schema_id: "map_events",
      rev,
      offset,
      limit: 100,
    });
    const parsedList = parseSearch(raw);
    if (!parsedList.ok) throw new Error(parsedList.error);
    matching.push(
      ...parsedList.value.items.filter((i) => i.id.startsWith(prefix)).map((i) => i.id),
    );
    if (!parsedList.value.truncated || parsedList.value.next_offset === null) break;
    offset = parsedList.value.next_offset;
  }

  const fetched = await Promise.all(
    matching.map(async (id) => {
      const parsed = parseGet(
        await invokeCommand("entity_get", {
          project_id: projectId,
          schema_id: "map_events",
          entity_id: id,
          rev,
        }),
      );
      if (!parsed.ok || parsed.value.project_id !== projectId || parsed.value.rev !== rev)
        return null;
      const ev = parseMapEventRecord(parsed.value.record);
      return ev.ok ? ev.value : null;
    }),
  );
  return { map: mapRes.value, events: fetched.filter((e): e is MapEventMarker => e !== null) };
}
