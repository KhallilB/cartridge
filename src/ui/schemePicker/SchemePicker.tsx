import { Button } from "@kb.ui/react";
import { useEffect, useRef, useState } from "react";
import { SCHEMES, SCHEME_IDS, type SchemeId, computeSchemePalette, formatOklch } from "../schemes";

interface SchemePickerProps {
  projectId: string;
  automatic: SchemeId;
  onSchemeChange?: (scheme: SchemeId) => void;
}

const storageKey = (projectId: string) => `cartridge.ui.scheme.${projectId}`;

/** The scheme picked for this project, or null while it follows the automatic one. */
export const readSchemeOverride = (projectId: string) => readOverride(storageKey(projectId));

function readOverride(key: string) {
  try {
    const stored = window.localStorage.getItem(key);
    return SCHEME_IDS.find((id) => id === stored) ?? null;
  } catch {
    return null;
  }
}

export function SchemePicker(props: SchemePickerProps) {
  return <ProjectPicker key={props.projectId} {...props} />;
}

function ProjectPicker({ projectId, automatic, onSchemeChange }: SchemePickerProps) {
  const key = storageKey(projectId);
  const [override, setOverride] = useState(() => readOverride(key));
  const [unsaved, setUnsaved] = useState(false);
  const effective = override ?? automatic;
  const lastReported = useRef<SchemeId | undefined>(undefined);

  useEffect(() => {
    if (!onSchemeChange) {
      lastReported.current = undefined;
      return;
    }
    if (lastReported.current === effective) return;
    lastReported.current = effective;
    onSchemeChange(effective);
  }, [effective, onSchemeChange]);

  function choose(choice: SchemeId | null) {
    setOverride(choice);
    try {
      if (choice === null) window.localStorage.removeItem(key);
      else window.localStorage.setItem(key, choice);
      setUnsaved(false);
    } catch {
      setUnsaved(true);
    }
  }
  return (
    <fieldset>
      <legend>Project colour</legend>
      <div style={{ display: "flex", flexWrap: "wrap", gap: "0.5rem" }}>
        {[null, ...SCHEME_IDS].map((choice) => {
          const id = choice ?? automatic;
          const selected = choice === override;
          return (
            <Button
              key={choice ?? "auto"}
              type="button"
              size="sm"
              aria-pressed={selected}
              variant={selected ? "primary" : "secondary"}
              onClick={() => choose(choice)}
            >
              <span
                aria-hidden="true"
                style={{
                  display: "inline-block",
                  width: "1em",
                  height: "1em",
                  borderRadius: "50%",
                  border: "1px solid currentColor",
                  backgroundColor: formatOklch(computeSchemePalette(id).body),
                }}
              />
              {choice ? SCHEMES[id].label : `Automatic (${SCHEMES[id].label})`}
              {selected && <span aria-hidden="true">✓</span>}
            </Button>
          );
        })}
      </div>
      {unsaved && <output>Couldn’t save this colour. It only applies for now.</output>}
    </fieldset>
  );
}
