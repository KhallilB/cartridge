import { expect, it } from "vitest";
import defaults from "../../fixtures/shared/controller-defaults.json";
import keys from "../../fixtures/shared/keys.json";
import schemes from "../../fixtures/shared/schemes.json";
import springSteps from "../../fixtures/shared/spring-steps.json";
import springs from "../../fixtures/shared/springs.json";
import carried from "../../ios/CartridgeKit/Sources/CartridgeKit/Look/schemes.json";
import { sharedFixtures } from "../testing/sharedFixtures";

// Another processor may round the last digits differently.
expect.addEqualityTesters([
  (one: unknown, other: unknown) =>
    typeof one === "number" && typeof other === "number"
      ? Math.abs(one - other) <= 1e-12
      : undefined,
]);

it("the files the iPhone reads match the desktop: run node scripts/shared-fixtures.mjs", () => {
  const files = {
    springs,
    "spring-steps": springSteps,
    schemes,
    keys,
    "controller-defaults": defaults,
  };
  expect(files).toEqual(sharedFixtures(defaults.actions));
});

it("the iPhone app carries the same colours", () => {
  expect(carried).toEqual(schemes);
});

it("the iPhone's own actions use buttons no key has", () => {
  expect(defaults.actions).toEqual({ fast: "r2", tray: "l2", loadVersion: "r3" });
  const used = Object.values({ ...defaults.nintendo, ...defaults.actions });
  expect(new Set(used).size).toBe(13);
});
