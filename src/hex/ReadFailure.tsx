import { Button, Callout } from "@kb.ui/react";
import type { MouseEvent } from "react";

export interface ReadFailureProps {
  readonly title: string;
  readonly message: string;
  readonly onRetry: () => void;
}

export function ReadFailure({ title, message, onRetry }: ReadFailureProps) {
  const retry = (event: MouseEvent<HTMLElement>) => {
    // A good answer removes this button, so focus moves to the panel that stays.
    event.currentTarget.closest<HTMLElement>('[role="tabpanel"]')?.focus();
    onRetry();
  };
  return (
    <Callout
      role="alert"
      tone="danger"
      icon="!"
      title={title}
      actions={
        <Button variant="secondary" size="sm" onClick={retry}>
          Try again
        </Button>
      }
    >
      {message}
    </Callout>
  );
}
