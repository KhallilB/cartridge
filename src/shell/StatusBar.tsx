import { Badge, Button, Status } from "@kb.ui/react";
import type { ReactNode } from "react";
import type { CapabilityDescriptor } from "../ipc/types";
import { ActionTooltip } from "../ui/ActionTooltip";
import type { useMotionPreference } from "../ui/motionPreference";
import { capabilityCopy } from "./capabilityCopy";

interface StatusBarProps {
  /** Undefined before a game is open; null when no profile matches it. */
  profileId?: string | null;
  capabilities?: readonly CapabilityDescriptor[];
  motion: ReturnType<typeof useMotionPreference>;
  children?: ReactNode;
}

export function StatusBar({ profileId, capabilities, motion, children }: StatusBarProps) {
  const toggleLabel = motion.reduced ? "Enable motion" : "Reduce motion";
  const action = motion.system ? "Motion reduced by system" : toggleLabel;
  const missing = capabilities?.filter((cap) => !cap.available) ?? [];
  return (
    <footer className="ws-statusbar crt-voice-counts" aria-label="Project status">
      {children}
      {profileId !== undefined && (
        <ActionTooltip
          label={
            profileId
              ? "Cartridge can show this game's records"
              : "You can play this game and read its bytes"
          }
          detail={profileId}
        >
          <Badge appearance="plain" preserveCase className="wb-layer" tabIndex={0}>
            {profileId ? "Game recognised" : "Game not recognised"}
          </Badge>
        </ActionTooltip>
      )}
      <div className="wb-cap-list">
        {missing.map((cap) => {
          const [name, description] = capabilityCopy(cap.kind);
          return (
            <ActionTooltip key={cap.kind} label={description ?? name} detail={cap.reason}>
              <Status
                aria-description={cap.reason ?? description ?? undefined}
                tabIndex={0}
                compact
                appearance="chip"
                tone="warning"
                icon={<span aria-hidden="true">○</span>}
              >
                No {name}
              </Status>
            </ActionTooltip>
          );
        })}
      </div>
      <ActionTooltip label={action}>
        <Button
          variant="ghost"
          size="sm"
          aria-label={action}
          aria-pressed={motion.reduced}
          aria-disabled={motion.system}
          onClick={motion.system ? undefined : motion.toggle}
        >
          <span aria-hidden="true">≋</span>
          Motion: {motion.reduced ? "Reduced" : "On"}
        </Button>
      </ActionTooltip>
    </footer>
  );
}
