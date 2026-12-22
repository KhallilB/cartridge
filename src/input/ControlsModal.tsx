import { Button, Callout, Dialog, Switch, ToggleButton, ToggleGroup } from "@kb.ui/react";
import { type RefObject, useCallback, useEffect, useRef, useState } from "react";
import { QuickSetupWizard } from "./QuickSetupWizard";
import {
  applyBinding,
  detectGamepadCapture,
  findConflict,
  formatAxisBinding,
  formatKeyCode,
  isBindableKey,
  resetScope,
  resolveScopeProfile,
  updateScopeProfile,
} from "./controlsModel";
import { type InputManager, KeyboardInputSource } from "./gamepad";
import { NINTENDO_AB_BUTTONS, XBOX_AB_BUTTONS, resolveProfile } from "./profiles";
import {
  type CapturedInput,
  GBA_ACTIONS,
  GBA_KEY_BITS,
  type GbaAction,
  type ProfileScope,
  type ProfileStore,
} from "./types";
import "./controls.css";

interface PendingConflict {
  readonly action: GbaAction;
  readonly conflictWith: GbaAction;
  readonly captured: CapturedInput;
}

export interface ControlsModalProps {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly input: InputManager;
  readonly store: ProfileStore;
  readonly controllerId: string | null;
  readonly projectId: string | null;
  readonly onStoreChange: (next: ProfileStore) => void;
  readonly triggerRef?: RefObject<HTMLElement | null>;
}

const SCOPE_LABELS: readonly { readonly value: ProfileScope; readonly label: string }[] = [
  { value: "global", label: "Global" },
  { value: "controller", label: "This Controller" },
  { value: "project", label: "This Project" },
];

export function ControlsModal({
  open,
  onOpenChange,
  input,
  store,
  controllerId,
  projectId,
  onStoreChange,
  triggerRef,
}: ControlsModalProps) {
  const [scope, setScope] = useState<ProfileScope>("global");
  const [capturing, setCapturing] = useState<GbaAction | null>(null);
  const [conflict, setConflict] = useState<PendingConflict | null>(null);
  const [wizardOpen, setWizardOpen] = useState(false);
  const [pressedMask, setPressedMask] = useState(0);

  const activeScope: ProfileScope =
    scope === "controller" && !controllerId
      ? "global"
      : scope === "project" && !projectId
        ? "global"
        : scope;
  const profile = resolveScopeProfile(store, activeScope, controllerId, projectId);

  const commitCaptured = useCallback(
    (action: GbaAction, captured: CapturedInput, mode: "replace" | "swap") => {
      onStoreChange(
        applyBinding(store, activeScope, controllerId, projectId, action, captured, mode),
      );
    },
    [activeScope, controllerId, onStoreChange, projectId, store],
  );

  // Reads the sources directly: InputManager.poll would also run workbench hotkeys.
  useEffect(() => {
    if (!open || wizardOpen || capturing) return;
    const keyboard = new KeyboardInputSource();
    const onKeyDown = (e: KeyboardEvent) => {
      // macOS sends no keyup for keys released while Cmd is down.
      if (e.metaKey || e.ctrlKey || e.altKey) keyboard.clear();
      else keyboard.keyDown(e.code);
    };
    const onKeyUp = (e: KeyboardEvent) => keyboard.keyUp(e.code);
    const onBlur = () => keyboard.clear();
    let active = true;
    let raf = 0;
    const tick = () => {
      if (!active) return;
      const tested = resolveProfile(store, controllerId, projectId);
      const mask = keyboard.poll(tested).mask | input.gamepad.poll(tested).mask;
      setPressedMask((prev) => (prev === mask ? prev : mask));
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    window.addEventListener("keydown", onKeyDown, { capture: true });
    window.addEventListener("keyup", onKeyUp, { capture: true });
    window.addEventListener("blur", onBlur);
    return () => {
      active = false;
      cancelAnimationFrame(raf);
      window.removeEventListener("keydown", onKeyDown, { capture: true });
      window.removeEventListener("keyup", onKeyUp, { capture: true });
      window.removeEventListener("blur", onBlur);
    };
  }, [capturing, controllerId, input, open, projectId, store, wizardOpen]);

  // Single-action capture listens for next keyboard key, gamepad button, or axis > 0.6.
  useEffect(() => {
    if (!open || !capturing) return;
    const handleCapture = (captured: CapturedInput) => {
      setCapturing(null);
      const scoped = resolveScopeProfile(store, activeScope, controllerId, projectId);
      const other = findConflict(scoped, capturing, captured);
      if (other) setConflict({ action: capturing, conflictWith: other, captured });
      else commitCaptured(capturing, captured, "replace");
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (!isBindableKey(e)) return;
      e.preventDefault();
      e.stopPropagation();
      if (e.code === "Escape") {
        setCapturing(null);
        return;
      }
      if (!e.repeat) handleCapture({ kind: "key", code: e.code });
    };
    let active = true;
    let raf = 0;
    const poll = () => {
      if (!active) return;
      const captured = detectGamepadCapture(input.gamepad.currentGamepad());
      if (captured) {
        active = false;
        handleCapture(captured);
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
  }, [activeScope, capturing, commitCaptured, controllerId, input.gamepad, open, projectId, store]);

  const quickSetupRef = useRef<HTMLButtonElement>(null);
  const closeWizard = () => {
    setWizardOpen(false);
    // The wizard held focus and is about to unmount.
    quickSetupRef.current?.focus();
  };

  const handleOpenChange = (next: boolean) => {
    if (!next) {
      setCapturing(null);
      setConflict(null);
      setWizardOpen(false);
    }
    onOpenChange(next);
  };

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <Dialog.Content
        title="Controls"
        description={controllerId ? `Gamepad: ${controllerId}` : "Keyboard only"}
        data-theme="dark"
        className="ctr-dialog crt-voice-reads"
        finalFocus={() => triggerRef?.current ?? null}
      >
        <div className="ctr-body">
          <div className="ctr-row">
            <ToggleGroup
              aria-label="Profile scope"
              value={[activeScope]}
              onValueChange={(next) => {
                const picked = next.find((v) => v !== activeScope) as ProfileScope | undefined;
                if (!picked) return;
                setConflict(null);
                setScope(picked);
              }}
            >
              {SCOPE_LABELS.map(({ value, label }) => (
                <ToggleButton
                  key={value}
                  value={value}
                  size="sm"
                  disabled={
                    (value === "controller" && !controllerId) || (value === "project" && !projectId)
                  }
                >
                  {label}
                </ToggleButton>
              ))}
            </ToggleGroup>
            <Button
              ref={quickSetupRef}
              variant="secondary"
              size="sm"
              onClick={() => {
                setCapturing(null);
                setConflict(null);
                setWizardOpen(true);
              }}
            >
              Quick Setup
            </Button>
          </div>

          {wizardOpen ? (
            <QuickSetupWizard
              gamepad={input.gamepad}
              onAssign={(action, captured) => commitCaptured(action, captured, "replace")}
              onFinish={closeWizard}
              onCancel={closeWizard}
            />
          ) : (
            <>
              <div className="ctr-row">
                <ToggleGroup
                  aria-label="Face button preset"
                  value={[profile.preset]}
                  onValueChange={(next) => {
                    const picked = next.find((v) => v !== profile.preset);
                    if (picked !== "nintendo" && picked !== "xbox") return;
                    onStoreChange(
                      updateScopeProfile(store, activeScope, controllerId, projectId, {
                        preset: picked,
                        gamepadButtons:
                          picked === "nintendo" ? NINTENDO_AB_BUTTONS : XBOX_AB_BUTTONS,
                      }),
                    );
                  }}
                >
                  <ToggleButton value="nintendo" size="sm">
                    Nintendo A/B
                  </ToggleButton>
                  <ToggleButton value="xbox" size="sm">
                    Xbox A/B
                  </ToggleButton>
                </ToggleGroup>

                <Switch
                  label="Analog stick as D-pad"
                  size="sm"
                  checked={profile.analogToDpad !== false}
                  onCheckedChange={(checked) =>
                    onStoreChange(
                      updateScopeProfile(store, activeScope, controllerId, projectId, {
                        analogToDpad: checked,
                      }),
                    )
                  }
                />
              </div>

              <label className="ctr-slider-row">
                <span>Analog deadzone</span>
                <input
                  type="range"
                  min={0.15}
                  max={0.7}
                  step={0.05}
                  value={profile.deadzone}
                  onChange={(e) =>
                    onStoreChange(
                      updateScopeProfile(store, activeScope, controllerId, projectId, {
                        deadzone: Number(e.target.value),
                      }),
                    )
                  }
                />
                <output className="crt-voice-counts">{profile.deadzone.toFixed(2)}</output>
              </label>

              {capturing && (
                <output className="ctr-capture-prompt">
                  Press any button or move stick for <strong>{capturing}</strong> (Escape to cancel)
                </output>
              )}

              {conflict && (
                <Callout
                  role="alert"
                  tone="warning"
                  title={`Already bound to ${conflict.conflictWith}`}
                >
                  <div className="ctr-row">
                    <span>Choose whether to swap with {conflict.conflictWith} or replace.</span>
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() => {
                        commitCaptured(conflict.action, conflict.captured, "swap");
                        setConflict(null);
                      }}
                    >
                      Swap
                    </Button>
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() => {
                        commitCaptured(conflict.action, conflict.captured, "replace");
                        setConflict(null);
                      }}
                    >
                      Replace
                    </Button>
                    <Button variant="ghost" size="sm" onClick={() => setConflict(null)}>
                      Cancel
                    </Button>
                  </div>
                </Callout>
              )}

              <fieldset className="ctr-tester" aria-label="Live button tester">
                {GBA_ACTIONS.map((action) => {
                  const pressed = (pressedMask & GBA_KEY_BITS[action]) !== 0;
                  return (
                    <span
                      key={action}
                      data-testid={`tester-${action}`}
                      data-pressed={pressed ? "true" : "false"}
                      className="ctr-tester-chip crt-voice-counts"
                    >
                      {action}
                    </span>
                  );
                })}
              </fieldset>

              <div className="ctr-bindings">
                {GBA_ACTIONS.map((action) => {
                  const axis = profile.gamepadAxes?.[action];
                  return (
                    <div key={action} className="ctr-binding-row">
                      <span className="ctr-action-name crt-voice-names">{action}</span>
                      <Button
                        variant={capturing === action ? "primary" : "secondary"}
                        size="sm"
                        aria-label={`Bind keyboard ${action}`}
                        onClick={() => {
                          setConflict(null);
                          setCapturing(action);
                        }}
                      >
                        {formatKeyCode(profile.keyboard[action])}
                      </Button>
                      <span className="ctr-pad-label crt-voice-counts">
                        {axis ? formatAxisBinding(axis) : `Btn ${profile.gamepadButtons[action]}`}
                      </span>
                    </div>
                  );
                })}
              </div>
            </>
          )}
        </div>

        <Dialog.Actions>
          <Button
            variant="ghost"
            size="sm"
            onClick={() => {
              setConflict(null);
              setCapturing(null);
              onStoreChange(resetScope(store, activeScope, controllerId, projectId));
            }}
          >
            Reset to Defaults
          </Button>
          <Dialog.Close render={<Button variant="secondary" size="sm" />}>Done</Dialog.Close>
        </Dialog.Actions>
      </Dialog.Content>
    </Dialog>
  );
}
