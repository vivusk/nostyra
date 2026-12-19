// Shared Settings button: one place for the outline / accent button classes that
// every section used to copy. Sizes match the heights already in use (h-9/10/11).
import type { ButtonHTMLAttributes } from "react";

type Variant = "primary" | "secondary";
type Size = "sm" | "md" | "lg";

interface SettingsButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  size?: Size;
  /** Replaces the size's horizontal padding. Never pass `px-*` via className:
   *  Tailwind resolves conflicts by stylesheet order, not class order. */
  padX?: "px-3" | "px-4" | "px-5";
}

const BASE = "cursor-pointer rounded-control font-body font-bold disabled:cursor-default disabled:opacity-50 phone:min-h-11 phone:px-3";

const VARIANTS: Record<Variant, string> = {
  primary: "border-0 bg-accent-strong text-white hover:bg-accent",
  secondary: "border border-border-strong bg-transparent text-text-soft hover:text-white",
};

const SIZES: Record<Size, { height: string; padX: string; text: string }> = {
  sm: { height: "h-9", padX: "px-3", text: "text-xs" },
  md: { height: "h-10", padX: "px-4", text: "text-sm" },
  lg: { height: "h-11", padX: "px-5", text: "text-sm" },
};

export function SettingsButton({ variant = "secondary", size = "lg", padX, type = "button", className, ...rest }: SettingsButtonProps) {
  const s = SIZES[size];
  const classes = [BASE, VARIANTS[variant], s.height, padX ?? s.padX, s.text, className].filter(Boolean).join(" ");
  return <button type={type} className={classes} {...rest} />;
}
