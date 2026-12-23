import { useLayoutEffect, useRef } from "react";
import "./sprite.css";

export interface SpriteProps {
  /** Missing while it is being read, which keeps its space. */
  readonly image?: ImageData;
  /** Half size is for a small picture beside a name. It is exact on a Retina screen. */
  readonly scale: 0.5 | 1 | 2;
  /** Left out when the words beside it say the same. */
  readonly label?: string;
}

/** A picture from the game, on neutral grey. */
export function Sprite({ image, scale, label }: SpriteProps) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useLayoutEffect(() => {
    if (image) canvas.current?.getContext("2d")?.putImageData(image, 0, 0);
  }, [image]);
  return (
    <canvas
      ref={canvas}
      className="crt-sprite"
      data-scale={scale}
      width={image?.width ?? 1}
      height={image?.height ?? 1}
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
    />
  );
}
