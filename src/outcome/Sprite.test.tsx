// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it } from "vitest";
import { stubDrawing } from "../testing/fakePictures";
import { Sprite } from "./Sprite";

beforeEach(stubDrawing);
afterEach(cleanup);

it.each([
  [16, 16, "few"],
  [32, 48, undefined],
  [64, 64, undefined],
  [120, 80, "many"],
])("gives a %i by %i picture room for whole dots", (width, height, dots) => {
  const image = new ImageData(new Uint8ClampedArray(width * height * 4), width, height);
  render(<Sprite image={image} scale={2} label="Gull" />);
  const { style, dataset } = screen.getByRole("img", { name: "Gull" });
  expect(style.getPropertyValue("--crt-sprite-columns")).toBe(`${width}`);
  expect(style.getPropertyValue("--crt-sprite-rows")).toBe(`${height}`);
  expect(dataset.dots).toBe(dots);
});
