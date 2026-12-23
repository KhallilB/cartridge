import { type CSSProperties, useLayoutEffect, useRef } from "react";
import "./sprite.css";

export interface SpriteProps {
  /** Missing while it is being read, which keeps its space. */
  readonly image?: ImageData;
  /** Half size is for a small picture beside a name. It is exact on a Retina screen. */
  readonly scale: 0.5 | 1 | 2;
  /** Left out when the words beside it say the same. */
  readonly label?: string;
}

/** Pictures up to this size grow even in a small square, and larger than that shrink in any. */
const FEW_DOTS = 32;
const MANY_DOTS = 64;

/** A picture from the game, of any size, on a neutral grey square. */
export function Sprite({ image, scale, label }: SpriteProps) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useLayoutEffect(() => {
    if (image) canvas.current?.getContext("2d")?.putImageData(image, 0, 0);
  }, [image]);
  const [columns, rows] = [image?.width ?? 1, image?.height ?? 1];
  const longest = Math.max(columns, rows);
  return (
    <canvas
      ref={canvas}
      className="crt-sprite"
      data-scale={scale}
      data-dots={longest <= FEW_DOTS ? "few" : longest > MANY_DOTS ? "many" : undefined}
      style={{ "--crt-sprite-columns": columns, "--crt-sprite-rows": rows } as CSSProperties}
      width={columns}
      height={rows}
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
    />
  );
}
