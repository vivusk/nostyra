// node --test: names as other devices show them.
import assert from "node:assert/strict";
import { test } from "node:test";
import { browserName } from "./device-name.ts";

const MAC = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko)";

test("browser and system", () => {
  const names: [string, number, string][] = [
    [`${MAC} Chrome/143.0.0.0 Safari/537.36`, 0, "Chrome on macOS"],
    ["Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0", 0, "Edge on Windows"],
    ["Mozilla/5.0 (X11; Linux x86_64; rv:153.0) Gecko/20100101 Firefox/153.0", 0, "Firefox on Linux"],
    [`${MAC} Version/27.0 Safari/605.1.15`, 5, "Safari on iPad"],
    ["something else", 0, "Browser"],
  ];
  for (const [userAgent, maxTouchPoints, name] of names) assert.equal(browserName({ userAgent, maxTouchPoints }), name);
});
