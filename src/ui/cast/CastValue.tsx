import { NumberField, type NumberFieldProps } from "@kb.ui/react";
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
type ForwardedNumberProps = Pick<
  NumberFieldProps,
  | "label"
  | "value"
  | "onValueChange"
  | "min"
  | "max"
  | "step"
  | "size"
  | "disabled"
  | "readOnly"
  | "error"
>;
export interface CastValueProps extends ForwardedNumberProps {
  readonly status: CastValueStatus;
  readonly scheme?: SchemeId;
  readonly rendererFactory?: CastRendererFactory;
  readonly className?: string;
}

export function CastValue({
  status,
  scheme,
  size = "sm",
  disabled = false,
  readOnly = false,
  rendererFactory,
  className,
  ...fieldProps
}: CastValueProps) {
  const statusId = useId();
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
        {...fieldProps}
        size={size}
        disabled={disabled}
        readOnly={readOnly || status === "sealed"}
        aria-describedby={statusId}
        classNames={NUMBER_FIELD_CLASSES}
      />
    </CastSurface>
  );
}
