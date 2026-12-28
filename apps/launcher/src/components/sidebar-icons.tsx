// Inline stroke icons from the approved mockup; decorative (aria-hidden), colored by currentColor.
import logoMarkUrl from "../assets/nostyra-logo-mark.svg";

/** Nostyra logo mark (gamepad pill: D-pad + face-button X) from the shared SVG file;
 *  the app icon source draws the same mark on the app background. */
export function NostyraLogoMark() {
  return <img src={logoMarkUrl} width={28} height={28} alt="" aria-hidden="true" />;
}

const strokeProps = {
  width: 20,
  height: 20,
  viewBox: "0 0 24 24",
  fill: "none",
  stroke: "currentColor",
  strokeWidth: 2,
  "aria-hidden": true,
} as const;

export function HomeIcon() {
  return (
    <svg {...strokeProps}>
      <path d="M3 11l9-7 9 7" />
      <path d="M5 10v10h14V10" />
    </svg>
  );
}

export function LibraryIcon() {
  return (
    <svg {...strokeProps}>
      <rect x="3" y="3" width="7" height="7" rx="1.5" />
      <rect x="14" y="3" width="7" height="7" rx="1.5" />
      <rect x="3" y="14" width="7" height="7" rx="1.5" />
      <rect x="14" y="14" width="7" height="7" rx="1.5" />
    </svg>
  );
}

export function SettingsIcon() {
  return (
    <svg {...strokeProps}>
      <circle cx="12" cy="12" r="3" />
      <path
        d="M10.3 5L10.5 2.1L13.5 2.1L13.7 5L15.8 5.9L17.9 4L20 6.1L18.1 8.2L19 10.3L21.9 10.5L21.9 13.5L19 13.7L18.1 15.8L20 17.9L17.9 20L15.8 18.1L13.7 19L13.5 21.9L10.5 21.9L10.3 19L8.2 18.1L6.1 20L4 17.9L5.9 15.8L5 13.7L2.1 13.5L2.1 10.5L5 10.3L5.9 8.2L4 6.1L6.1 4L8.2 5.9z"
        strokeLinejoin="round"
      />
    </svg>
  );
}

export function WhatsNewIcon() {
  return (
    <svg {...strokeProps}>
      <path d="M12 3l2.2 6.8L21 12l-6.8 2.2L12 21l-2.2-6.8L3 12l6.8-2.2z" strokeLinejoin="round" />
    </svg>
  );
}

export function ChevronRightIcon() {
  return (
    <svg {...strokeProps} className="shrink-0 text-muted">
      <path d="M9 6l6 6-6 6" />
    </svg>
  );
}

export function InfoIcon() {
  return (
    <svg {...strokeProps} width={18} height={18} strokeLinecap="round">
      <circle cx="12" cy="12" r="9" />
      <path d="M12 11.5v5M12 7.75v.01" />
    </svg>
  );
}
