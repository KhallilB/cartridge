import { useEffect, useRef, useState } from "react";
import {
  GBA_HEIGHT,
  GBA_KEY_A,
  GBA_WIDTH,
  bootHomebrew,
  isTauriRuntime,
  paintRgbaFrame,
  stepFrameBinary,
} from "./emulator";

export const APP_TITLE = "Cartridge";

export function App() {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const keysRef = useRef<number>(0);
  const [status, setStatus] = useState<string>("Idle");
  const [holdingA, setHoldingA] = useState<boolean>(false);

  useEffect(() => {
    if (!isTauriRuntime()) {
      setStatus("WebView preview (Tauri backend inactive)");
      return;
    }

    let cancelled = false;
    let rafId = 0;

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "z" || e.key === "Z" || e.key === "Enter") {
        keysRef.current |= GBA_KEY_A;
        setHoldingA(true);
      }
    };
    const onKeyUp = (e: KeyboardEvent) => {
      if (e.key === "z" || e.key === "Z" || e.key === "Enter") {
        keysRef.current &= ~GBA_KEY_A;
        setHoldingA(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);

    const tick = async () => {
      if (cancelled) return;
      const ctx = canvasRef.current?.getContext("2d");
      if (ctx) {
        try {
          const frame = await stepFrameBinary(keysRef.current);
          paintRgbaFrame(ctx, frame);
        } catch (err) {
          setStatus(`Frame error: ${String(err)}`);
          return;
        }
      }
      if (!cancelled) {
        rafId = requestAnimationFrame(() => {
          void tick();
        });
      }
    };

    void bootHomebrew()
      .then((rate) => {
        if (cancelled) return;
        setStatus(`Running homebrew (${rate} Hz)`);
        rafId = requestAnimationFrame(() => {
          void tick();
        });
      })
      .catch((err) => {
        if (!cancelled) setStatus(`Boot failed: ${String(err)}`);
      });

    return () => {
      cancelled = true;
      cancelAnimationFrame(rafId);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
    };
  }, []);

  const toggleHoldA = () => {
    const next = !holdingA;
    keysRef.current = next ? keysRef.current | GBA_KEY_A : keysRef.current & ~GBA_KEY_A;
    setHoldingA(next);
  };

  return (
    <main>
      <h1>{APP_TITLE}</h1>
      <p>{status}</p>
      <canvas
        ref={canvasRef}
        width={GBA_WIDTH}
        height={GBA_HEIGHT}
        style={{ width: GBA_WIDTH * 2, height: GBA_HEIGHT * 2, imageRendering: "pixelated" }}
      />
      <div>
        <button type="button" onClick={toggleHoldA}>
          {holdingA ? "Release A" : "Hold A"}
        </button>
      </div>
    </main>
  );
}
