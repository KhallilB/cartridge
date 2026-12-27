import { Button, ToggleButton } from "@kb.ui/react";
import { useEffect, useRef } from "react";
import { type SuggestedPerson, byMap } from "./people";

/** Which of several a review shows, and how to go to another. */
export interface PeopleSteps {
  /** The open map. */
  readonly mapId: string;
  /** The key of whoever is shown. */
  readonly person: string | undefined;
  /** Gets whom it shows when nobody was chosen, or they are gone. */
  readonly onStart: (person: string) => void;
  readonly onStep: (person: SuggestedPerson) => void;
}

export interface SuggestedPeopleProps extends Pick<PeopleSteps, "onStep"> {
  readonly people: readonly SuggestedPerson[];
  readonly at: SuggestedPerson | undefined;
}

const show = (name?: Element | null) => name?.scrollIntoView?.({ block: "nearest" });

/** Everyone a suggestion changes, map by map, with a way from one to the next. */
export function SuggestedPeople({ people, at, onStep }: SuggestedPeopleProps) {
  const maps = byMap(people);
  const all = maps.flatMap(({ people }) => people);
  const now = all.findIndex(({ key }) => key === at?.key);
  const list = useRef<HTMLDivElement>(null);
  const atKey = at?.key;
  // biome-ignore lint/correctness/useExhaustiveDependencies: whoever is chosen comes into view.
  useEffect(() => {
    show(list.current?.querySelector("[aria-pressed=true]"));
  }, [atKey]);
  const step = (label: string, to: SuggestedPerson | undefined) => (
    <Button
      type="button"
      variant="secondary"
      size="sm"
      disabled={!to}
      focusableWhenDisabled
      onClick={() => to && onStep(to)}
    >
      {label}
    </Button>
  );
  return (
    <nav className="crt-suggested-people" aria-label="Who this changes">
      <div ref={list} className="crt-people-list">
        {maps.map(({ id, name, people }) => (
          // biome-ignore lint/a11y/useSemanticElements: a fieldset is for a form's values.
          <div key={id} role="group" aria-label={name}>
            {maps.length > 1 && <p aria-hidden="true">{name}</p>}
            {people.map((person) => (
              <ToggleButton
                key={person.key}
                data-person={person.key}
                size="sm"
                pressed={person.key === atKey}
                onPressedChange={() => onStep(person)}
                // A browser leaves one that is partly in view where it is.
                onKeyUp={({ key, currentTarget }) => key === "Tab" && show(currentTarget)}
              >
                {person.label}
                {!person.isChanged && ", no change"}
              </ToggleButton>
            ))}
          </div>
        ))}
      </div>
      <div className="crt-people-steps">
        {step("Previous", all[now - 1])}
        <output className="wb-palette-meta">
          <span className="crt-sr-only">{at?.label}, </span>
          <span>{`${now + 1} of ${all.length}`}</span>
        </output>
        {step("Next", all[now + 1])}
      </div>
    </nav>
  );
}
