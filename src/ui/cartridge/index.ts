export { CartridgeDock, type CartridgeDockProps } from "./CartridgeDock";
export {
  CartridgeObject,
  resetActiveCartridgeCountForTests,
  type CartridgeObjectProps,
} from "./CartridgeObject";
export { CoreSample, type CoreSampleProps } from "./CoreSample";
export {
  CANONICAL_METAL_RGB,
  DOCK_MATERIAL,
  computeDockDip,
  createDockRendererOn,
  createWebGL2DockRenderer,
  resolveDockPaletteRgb,
  type DockRendererFactory,
  type DockRendererPort,
  type DockUniforms,
} from "./dockShader";
export {
  CARTRIDGE_BOX,
  DOCK_BOX,
  MAX_VISIBLE_RIDGES,
  buildCartridgeOutlinePath,
  computeCoreSampleRidges,
  computeDetailVisibility,
  type CoreSampleRidge,
  type DetailVisibility,
  type RevisionEntry,
  type RevisionProvenance,
  type RidgePattern,
} from "./geometry";
export { createMomentsController } from "./momentsController";
