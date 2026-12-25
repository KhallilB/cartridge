import { DEFAULT_DEADZONE, NINTENDO_AB_BUTTONS, XBOX_AB_BUTTONS } from "../input/profiles";
import { GBA_ACTIONS, GBA_KEY_BITS, type GamepadButtonBindings } from "../input/types";
import { CANONICAL_METAL_RGB } from "../ui/cartridge/dockShader";
import {
  type OklchColor,
  SCHEMES,
  SCHEME_IDS,
  computeSchemePalette,
  oklchToLinearSrgb,
  ridgeColor,
} from "../ui/schemes";
import { SPRINGS, type SpringConfig, stepSpring } from "../ui/springs";

const STEP = 1 / 60;
const STEPS = 30;
const TURNS_AT = 10;
const RIDGES = 12;

/** What Swift calls each button the browser numbers. */
const BUTTON_NAMES = [
  "south",
  "east",
  "west",
  "north",
  "l1",
  "r1",
  "l2",
  "r2",
  "options",
  "menu",
  "l3",
  "r3",
  "up",
  "down",
  "left",
  "right",
] as const;

/** Each step's value and speed. The target is 1 until step `turnsAt`, then 0. */
function steps(config: SpringConfig, turnsAt: number): number[][] {
  let state = { value: 0, velocity: 0, settled: false };
  return Array.from({ length: STEPS }, (_, step) => {
    state = stepSpring(state, step < turnsAt ? 1 : 0, config, STEP, false);
    return [state.value, state.velocity];
  });
}

function linear({ l, c, h }: OklchColor): number[] {
  return oklchToLinearSrgb(l, c, h).map((part) => Number(part.toFixed(6)));
}

const keyName = (action: string) => action.toLowerCase();

const buttonNames = (buttons: GamepadButtonBindings) =>
  Object.fromEntries(
    GBA_ACTIONS.map((action) => [keyName(action), BUTTON_NAMES[buttons[action] ?? -1]]),
  );

/** The files in `fixtures/shared`. `actions` are the iPhone's own, kept from the file itself. */
export function sharedFixtures(actions: Readonly<Record<string, string>>) {
  return {
    springs: Object.fromEntries(
      Object.entries(SPRINGS).map(([name, spring]) => [
        name,
        {
          frequency: spring.frequency,
          damping: spring.damping,
          rising: steps(spring, STEPS),
          turning: steps(spring, TURNS_AT),
        },
      ]),
    ),
    schemes: SCHEME_IDS.map((id) => {
      const { label, film, body, deep } = computeSchemePalette(id);
      return {
        id,
        name: label,
        film: linear(film),
        body: linear(body),
        deep: linear(deep),
        metal: [...CANONICAL_METAL_RGB[SCHEMES[id].metal]],
        ridges: Array.from({ length: RIDGES }, (_, index) => linear(ridgeColor(id, index))),
      };
    }),
    keys: Object.fromEntries(GBA_ACTIONS.map((action) => [keyName(action), GBA_KEY_BITS[action]])),
    "controller-defaults": {
      deadZone: DEFAULT_DEADZONE,
      nintendo: buttonNames(NINTENDO_AB_BUTTONS),
      xbox: buttonNames(XBOX_AB_BUTTONS),
      actions,
    },
  };
}
