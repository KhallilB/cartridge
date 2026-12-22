import { Button } from "@kb.ui/react";
import { useEffect, useRef, useState } from "react";
import { WIZARD_SEQUENCE, detectGamepadCapture, isBindableKey } from "./controlsModel";
import type { GamepadInputSource } from "./gamepad";
import type { CapturedInput, GbaAction } from "./types";

export interface QuickSetupWizardProps {
  readonly gamepad: GamepadInputSource;
  readonly onAssign: (action: GbaAction, input: CapturedInput) => void;
  readonly onFinish: () => void;
  readonly onCancel: () => void;
}

const isButtonPress = (e: KeyboardEvent) =>
  (e.code === "Enter" || e.code === "NumpadEnter" || e.code === "Space") &&
  e.target instanceof Element &&
  e.target.closest("button") !== null;

export function QuickSetupWizard({ gamepad, onAssign, onFinish, onCancel }: QuickSetupWizardProps) {
  const [step, setStep] = useState(0);
  const action = WIZARD_SEQUENCE[step];
  const rootRef = useRef<HTMLElement>(null);
  /** False until the controller is seen at rest, so one held press cannot bind two actions. */
  const releasedRef = useRef(false);

  // Off the buttons, so Enter and Space can be bound again at each step.
  // biome-ignore lint/correctness/useExhaustiveDependencies: step is the refocus trigger.
  useEffect(() => {
    rootRef.current?.focus();
  }, [step]);

  useEffect(() => {
    if (!action) {
      onFinish();
      return;
    }
    const advance = (captured: CapturedInput) => {
      releasedRef.current = false;
      onAssign(action, captured);
      if (step + 1 >= WIZARD_SEQUENCE.length) onFinish();
      else setStep((prev) => prev + 1);
    };
    // Shift may be the start of Shift+Tab, so it binds only when released on its own.
    let shift: string | null = null;
    const onKeyUp = (e: KeyboardEvent) => {
      if (shift === e.code) advance({ kind: "key", code: e.code });
    };
    const onKeyDown = (e: KeyboardEvent) => {
      const isShift = e.code === "ShiftLeft" || e.code === "ShiftRight";
      shift = isShift && isBindableKey(e) ? e.code : null;
      if (isShift || e.code === "Tab" || isButtonPress(e) || !isBindableKey(e)) return;
      e.preventDefault();
      e.stopPropagation();
      if (e.code === "Escape") {
        onCancel();
        return;
      }
      if (!e.repeat) advance({ kind: "key", code: e.code });
    };
    let active = true;
    let raf = 0;
    const poll = () => {
      if (!active) return;
      const captured = detectGamepadCapture(gamepad.currentGamepad());
      if (!captured) releasedRef.current = true;
      else if (releasedRef.current) {
        active = false;
        advance(captured);
        return;
      }
      raf = requestAnimationFrame(poll);
    };
    window.addEventListener("keydown", onKeyDown, { capture: true });
    window.addEventListener("keyup", onKeyUp, { capture: true });
    raf = requestAnimationFrame(poll);
    return () => {
      active = false;
      cancelAnimationFrame(raf);
      window.removeEventListener("keydown", onKeyDown, { capture: true });
      window.removeEventListener("keyup", onKeyUp, { capture: true });
    };
  }, [action, gamepad, onAssign, onCancel, onFinish, step]);

  if (!action) return null;

  return (
    <section ref={rootRef} tabIndex={-1} className="ctr-wizard" aria-label="Quick Setup Wizard">
      <p className="ctr-wizard-step crt-voice-counts">
        Step {step + 1} of {WIZARD_SEQUENCE.length}
      </p>
      <p className="ctr-wizard-prompt crt-voice-names">
        Press any button or move stick for <strong>{action}</strong>
      </p>
      <div className="ctr-wizard-actions">
        <Button
          variant="secondary"
          size="sm"
          disabled={step === 0}
          onClick={() => setStep((prev) => Math.max(0, prev - 1))}
        >
          Back
        </Button>
        <Button
          variant="secondary"
          size="sm"
          onClick={() => {
            if (step + 1 >= WIZARD_SEQUENCE.length) onFinish();
            else setStep((prev) => prev + 1);
          }}
        >
          Skip
        </Button>
        <Button variant="ghost" size="sm" onClick={onCancel}>
          Cancel
        </Button>
      </div>
    </section>
  );
}
