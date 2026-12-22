import { Badge, Button, Status } from "@kb.ui/react";
import type { CapabilityDescriptor } from "../ipc/types";
import { ActionTooltip } from "../ui/ActionTooltip";
import type { useMotionPreference } from "../ui/motionPreference";
import { capabilityCopy } from "./capabilityCopy";

interface StatusBarProps {
  profileId?: string | null;
  capabilities?: readonly CapabilityDescriptor[];
  motion: ReturnType<typeof useMotionPreference>;
}

export function StatusBar({ profileId, capabilities, motion }: StatusBarProps) {
  const action = motion.system
    ? "Motion reduced by system"
    : motion.reduced
      ? "Enable motion"
      : "Reduce motion";
  return (
    <footer className="wb-statusbar crt-voice-counts" aria-label="Capabilities and profile status">
      <ActionTooltip
        label={profileId ? "Use profile-specific tools" : "Inspect generic ROM data"}
        detail={profileId}
      >
        <Badge appearance="plain" preserveCase className="wb-layer" tabIndex={0}>
          {profileId ? `Layer 2 · ${profileId}` : "Layer 1 · Generic"}
        </Badge>
      </ActionTooltip>
      <div className="wb-cap-list">
        {capabilities?.map((cap) => {
          const [name, description] = capabilityCopy(cap.kind);
          return (
            <ActionTooltip key={cap.kind} label={description ?? name} detail={cap.reason}>
              <Status
                aria-description={cap.reason ?? description ?? undefined}
                tabIndex={0}
                compact
                appearance="chip"
                tone={cap.available ? "success" : "warning"}
                icon={<span aria-hidden="true">●</span>}
              >
                {name} {cap.available ? "on" : "off"}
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
          <svg
            width="14"
            height="14"
            viewBox="0 0 16 16"
            aria-hidden="true"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.5"
          >
            <path d="M1 8h3l2-5 4 10 2-5h3" />
          </svg>
          Motion: {motion.reduced ? "Reduced" : "On"}
        </Button>
      </ActionTooltip>
    </footer>
  );
}
