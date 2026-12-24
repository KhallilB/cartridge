import {
  SPRINGS,
  type SpringConfig,
  type SpringName,
  type SpringState,
  stepSpring,
} from "../../ui/springs";

/** One number on a spring. */
export class Axis {
  target: number;
  state: SpringState;
  private readonly config: SpringConfig;

  constructor(value: number, spring: SpringName) {
    this.target = value;
    this.state = { value, velocity: 0, settled: true };
    this.config = SPRINGS[spring];
  }

  get value(): number {
    return this.state.value;
  }

  get moving(): boolean {
    return !this.state.settled || this.state.value !== this.target;
  }

  place(value: number, velocity = 0): void {
    this.state = { value, velocity, settled: false };
  }

  kick(velocity: number): void {
    this.place(this.value, this.state.velocity + velocity);
  }

  step(dt: number, reduced: boolean): void {
    if (this.moving) this.state = stepSpring(this.state, this.target, this.config, dt, reduced);
  }
}
