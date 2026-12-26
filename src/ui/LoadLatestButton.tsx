import { Button } from "@kb.ui/react";
import { useState } from "react";

export interface LoadLatestButtonProps {
  /** Reports its own failure; the button only has to come back for another try. */
  readonly onLoad: () => Promise<void> | void;
}

/** Puts the newest version into the running game. */
export function LoadLatestButton({ onLoad }: LoadLatestButtonProps) {
  const [loading, setLoading] = useState(false);
  const load = async () => {
    setLoading(true);
    try {
      await onLoad();
    } catch {
      // Already reported by the loader.
    } finally {
      setLoading(false);
    }
  };
  return (
    <Button type="button" variant="primary" size="sm" loading={loading} onClick={() => void load()}>
      Load this version
    </Button>
  );
}
