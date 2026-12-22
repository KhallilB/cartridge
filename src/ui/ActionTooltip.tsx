import { Tooltip } from "@kb.ui/react";
import type { ComponentProps, ReactElement } from "react";

interface ActionTooltipProps {
  label: string;
  detail?: string | null;
  shortcut?: string;
  side?: ComponentProps<typeof Tooltip>["side"];
  children: ReactElement;
}

export function ActionTooltip({ label, detail, shortcut, side, children }: ActionTooltipProps) {
  return (
    <Tooltip
      delay={400}
      side={side}
      content={
        <>
          {label}
          {shortcut && <kbd>{` ${shortcut}`}</kbd>}
          {detail && <div>{detail}</div>}
        </>
      }
    >
      {children}
    </Tooltip>
  );
}
