const SLOW_FRAME_S = 0.024;
const SLOW_FRAMES_ALLOWED = 10;
const LOWEST = 0.45;

/** How large to draw while moving. Goes down only if that brings the frame rate back. */
export function createSharpness() {
  let scale = 1;
  let slow = 0;
  let capped = false;
  return {
    scale: () => scale,
    frame(seconds: number) {
      slow = seconds > SLOW_FRAME_S ? slow + 1 : 0;
      if (capped || slow <= SLOW_FRAMES_ALLOWED) return;
      slow = 0;
      // Still slow when small: the system caps the frame rate, so blur buys nothing.
      capped = scale < 1;
      scale = capped ? 1 : LOWEST;
    },
  };
}
