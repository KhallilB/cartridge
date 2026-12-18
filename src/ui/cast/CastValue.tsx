import { NumberField, type NumberFieldSize } from "@kb.ui/react";
import { useId } from "react";
import type { SchemeId } from "../schemes";
import { CastSurface } from "./CastSurface";
import type { CastMaterialState, CastRendererFactory, CastValueStatus } from "./types";

const STATUS_TO_MATERIAL: Readonly<Record<CastValueStatus, CastMaterialState>> = {
  suggested: "clear",
  approved: "filled",
  sealed: "sealed",
};

const STATUS_LABEL: Readonly<Record<CastValueStatus, string>> = {
  suggested: "Suggested",
  approved: "Decided",
  sealed: "Sealed",
};

const NUMBER_FIELD_CLASSES = {
  label: "crt-voice-names crt-cast-value-label",
  input: "crt-voice-counts crt-cast-value-input",
};

export interface CastValueProps {
  readonly label: string;
  readonly value: number | null;
  readonly onValueChange: (value: number | null) => void;
  readonly status: CastValueStatus;
  readonly scheme?: SchemeId;
  readonly min?: number;
  readonly max?: number;
  readonly step?: number;
  readonly size?: NumberFieldSize;
  readonly disabled?: boolean;
  readonly readOnly?: boolean;
  readonly error?: string;
  readonly rendererFactory?: CastRendererFactory;
  readonly className?: string;
}

export function CastValue({
  label,
  value,
  onValueChange,
  status,
  scheme,
  min,
  max,
  step,
  size = "sm",
  disabled = false,
  readOnly = false,
  error,
  rendererFactory,
  className,
}: CastValueProps) {
  const statusId = useId();
  const isReadOnly = readOnly || status === "sealed";
  // Clear glass is strictly for unapproved agent suggestions, never disabled states.
  const materialState: CastMaterialState =
    disabled && status === "suggested" ? "sealed" : STATUS_TO_MATERIAL[status];

  return (
    <CastSurface
      state={materialState}
      scheme={scheme}
      rendererFactory={rendererFactory}
      className={className ? `crt-cast-value ${className}` : "crt-cast-value"}
    >
      <div className="crt-cast-value-head">
        <span id={statusId} className="crt-cast-value-status crt-voice-names">
          {STATUS_LABEL[status]}
        </span>
      </div>
      <NumberField
        label={label}
        value={value}
        onValueChange={onValueChange}
        min={min}
        max={max}
        step={step}
        size={size}
        disabled={disabled}
        readOnly={isReadOnly}
        error={error}
        aria-describedby={statusId}
        classNames={NUMBER_FIELD_CLASSES}
      />
    </CastSurface>
  );
}
