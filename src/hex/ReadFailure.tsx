import { Button } from "@kb.ui/react";
import type { MouseEvent } from "react";
import { SlimAlert } from "../ui/SlimAlert";

export interface ReadFailureProps {
  readonly title: string;
  readonly message: string;
  readonly onRetry: () => void;
}

export function ReadFailure({ title, message, onRetry }: ReadFailureProps) {
  const retry = (event: MouseEvent<HTMLElement>) => {
    // A good answer removes this button, so focus moves to the panel that stays.
    event.currentTarget.closest<HTMLElement>("[data-tool-panel]")?.focus();
    onRetry();
  };
  return (
    <SlimAlert
      tone="danger"
      title={title}
      actions={
        <Button variant="secondary" size="sm" onClick={retry}>
          Try again
        </Button>
      }
    >
      {message}
    </SlimAlert>
  );
}
