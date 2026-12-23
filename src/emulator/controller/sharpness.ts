const SLOW_FRAME_S = 0.024;
const SLOW_FRAMES = 11;
const SMALL = 0.45;
/** Below this share of the old frame time, drawing smaller was worth it. */
const WORTH_IT = 0.85;
const TRIES = 2;

/** How large to draw while moving. Stays small only on a machine that gets faster for it. */
export function createSharpness() {
  let scale = 1;
  let run = 0;
  let seconds = 0;
  let before = 0;
  let tries = 0;
  let decided = false;
  const start = () => {
    run = 0;
    seconds = 0;
  };
  return {
    scale: () => scale,
    frame(took: number) {
      if (decided) return;
      if (scale === 1 && took <= SLOW_FRAME_S) return start();
      run += 1;
      seconds += took;
      if (run < SLOW_FRAMES) return;
      const now = seconds / run;
      start();
      if (scale === 1) {
        before = now;
        scale = SMALL;
        tries += 1;
        return;
      }
      decided = true;
      // No faster when small: the system caps the frame rate, as Low Power Mode does.
      if (now > before * WORTH_IT) scale = 1;
    },
    /** Between movements, a machine that was slow once gets another chance, in case it was a stall. */
    rest() {
      start();
      if (scale === 1 || tries >= TRIES) return;
      scale = 1;
      decided = false;
    },
  };
}
