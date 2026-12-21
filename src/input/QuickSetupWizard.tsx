import { Button } from "@kb.ui/react";
import { useEffect, useRef, useState } from "react";
import { WIZARD_SEQUENCE, detectGamepadCapture } from "./controlsModel";
import type { GamepadInputSource } from "./gamepad";
import type { CapturedInput, GbaAction } from "./types";

export interface QuickSetupWizardProps {
  readonly gamepad: GamepadInputSource;
  readonly onAssign: (action: GbaAction, input: CapturedInput) => void;
  readonly onFinish: () => void;
  readonly onCancel: () => void;
}

export function QuickSetupWizard({ gamepad, onAssign, onFinish, onCancel }: QuickSetupWizardProps) {
  const [step, setStep] = useState(0);
  const waitForReleaseRef = useRef(false);
  const action = WIZARD_SEQUENCE[step];

  useEffect(() => {
    if (!action) {
      onFinish();
      return;
    }
    const advance = (captured: CapturedInput) => {
      onAssign(action, captured);
      if (step + 1 >= WIZARD_SEQUENCE.length) onFinish();
      else setStep((prev) => prev + 1);
    };
    const onKeyDown = (e: KeyboardEvent) => {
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
      if (waitForReleaseRef.current) {
        if (!captured) waitForReleaseRef.current = false;
        raf = requestAnimationFrame(poll);
        return;
      }
      if (captured) {
        active = false;
        waitForReleaseRef.current = true;
        advance(captured);
        return;
      }
      raf = requestAnimationFrame(poll);
    };
    window.addEventListener("keydown", onKeyDown, { capture: true });
    raf = requestAnimationFrame(poll);
    return () => {
      active = false;
      cancelAnimationFrame(raf);
      window.removeEventListener("keydown", onKeyDown, { capture: true });
    };
  }, [action, gamepad, onAssign, onCancel, onFinish, step]);

  if (!action) return null;

  return (
    <section className="ctr-wizard" aria-label="Quick Setup Wizard">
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
