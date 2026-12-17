import type { ComponentPropsWithRef, HTMLAttributes, ReactNode } from "react";
import "./primitives.css";

function cx(...classes: ReadonlyArray<string | undefined | false>): string {
  return classes.filter(Boolean).join(" ");
}

export interface PanelHeaderProps extends HTMLAttributes<HTMLDivElement> {
  readonly title: string;
  readonly trailing?: ReactNode;
}

export function PanelHeader({ title, trailing, className, ...rest }: PanelHeaderProps) {
  return (
    <div className={cx("ui-panel-header", className)} {...rest}>
      <span className="ui-panel-header__title">{title}</span>
      {trailing !== undefined ? (
        <span className="ui-panel-header__trailing">{trailing}</span>
      ) : null}
    </div>
  );
}

export type BadgeTone = "neutral" | "ok" | "warn" | "err";

const TONE_GLYPHS: Readonly<Record<BadgeTone, string | null>> = {
  neutral: null,
  ok: "●",
  warn: "▲",
  err: "✕",
};

export interface BadgeProps extends Omit<HTMLAttributes<HTMLSpanElement>, "children"> {
  readonly tone?: BadgeTone;
  readonly glyph?: string;
  readonly children: ReactNode;
}

export function Badge({ tone = "neutral", glyph, children, className, ...rest }: BadgeProps) {
  const resolvedGlyph = glyph ?? TONE_GLYPHS[tone];
  return (
    <span
      className={cx("ui-badge", tone !== "neutral" && `ui-badge--${tone}`, className)}
      {...rest}
    >
      {resolvedGlyph ? (
        <span className="ui-badge__glyph" aria-hidden="true">
          {resolvedGlyph}
        </span>
      ) : null}
      <span className="ui-badge__label">{children}</span>
    </span>
  );
}

export type ButtonVariant = "default" | "primary" | "ghost";
export type ButtonSize = "sm" | "md";

export interface ButtonProps extends ComponentPropsWithRef<"button"> {
  readonly variant?: ButtonVariant;
  readonly size?: ButtonSize;
}

export function Button({
  variant = "default",
  size = "md",
  type = "button",
  className,
  ...rest
}: ButtonProps) {
  return (
    <button
      type={type}
      className={cx(
        "ui-btn",
        variant !== "default" && `ui-btn--${variant}`,
        size === "sm" && "ui-btn--sm",
        className,
      )}
      {...rest}
    />
  );
}

export interface ToolbarProps extends HTMLAttributes<HTMLDivElement> {
  readonly "aria-label": string;
}

export function Toolbar({ "aria-label": ariaLabel, className, children, ...rest }: ToolbarProps) {
  return (
    <div role="toolbar" aria-label={ariaLabel} className={cx("ui-toolbar", className)} {...rest}>
      {children}
    </div>
  );
}

export interface EmptyStateProps extends HTMLAttributes<HTMLDivElement> {
  readonly message: ReactNode;
  readonly hint?: ReactNode;
  readonly action?: ReactNode;
}

export function EmptyState({ message, hint, action, className, ...rest }: EmptyStateProps) {
  return (
    <div className={cx("ui-empty-state", className)} {...rest}>
      <p className="ui-empty-state__message">{message}</p>
      {hint !== undefined ? <p className="ui-empty-state__hint">{hint}</p> : null}
      {action !== undefined ? <div className="ui-empty-state__action">{action}</div> : null}
    </div>
  );
}

export interface KbdHintProps extends HTMLAttributes<HTMLElement> {
  readonly children: ReactNode;
}

export function KbdHint({ children, className, ...rest }: KbdHintProps) {
  return (
    <kbd className={cx("ui-kbd", className)} {...rest}>
      {children}
    </kbd>
  );
}

export type SectionCardVariant = "recessed" | "elevated";

export interface SectionCardProps extends HTMLAttributes<HTMLElement> {
  readonly title?: string;
  readonly trailing?: ReactNode;
  readonly variant?: SectionCardVariant;
  readonly children: ReactNode;
}

export function SectionCard({
  title,
  trailing,
  variant = "recessed",
  children,
  className,
  ...rest
}: SectionCardProps) {
  return (
    <section className={cx("ui-section-card", `ui-section-card--${variant}`, className)} {...rest}>
      {title !== undefined || trailing !== undefined ? (
        <div className="ui-section-card__header">
          {title !== undefined ? <h2 className="ui-section-card__title">{title}</h2> : null}
          {trailing !== undefined ? trailing : null}
        </div>
      ) : null}
      <div className="ui-section-card__body">{children}</div>
    </section>
  );
}
