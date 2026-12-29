// How this browser is called on the other devices ("Cloud (Chrome on Windows, 5 min ago)").

/** The parts of `navigator` that tell. */
export interface BrowserFacts {
  userAgent: string;
  maxTouchPoints: number;
}

const BROWSERS: [RegExp, string][] = [
  [/ Edg/, "Edge"],
  [/ OPR\//, "Opera"],
  [/ Firefox\//, "Firefox"],
  [/ (Chrome|CriOS)\//, "Chrome"],
  [/ Safari\//, "Safari"],
];
const SYSTEMS: [RegExp, string][] = [
  [/Android/, "Android"],
  [/iPhone/, "iPhone"],
  [/iPad/, "iPad"],
  [/CrOS/, "ChromeOS"],
  [/Windows/, "Windows"],
  [/Mac OS X/, "macOS"],
  [/Linux/, "Linux"],
];

export function browserName({ userAgent, maxTouchPoints }: BrowserFacts): string {
  const find = (names: [RegExp, string][]) => names.find(([pattern]) => pattern.test(userAgent))?.[1];
  const system = find(SYSTEMS);
  // An iPad says it is a Mac.
  const device = system === "macOS" && maxTouchPoints > 1 ? "iPad" : system;
  const browser = find(BROWSERS) ?? "Browser";
  return device ? `${browser} on ${device}` : browser;
}
