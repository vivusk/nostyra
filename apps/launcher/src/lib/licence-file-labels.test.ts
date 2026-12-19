import assert from "node:assert/strict";
import test from "node:test";
import { licenceFiles } from "./licence-file-labels.ts";

test("app and notices precede core files, preserving compound names", () => {
  assert.deepEqual(licenceFiles(["LICENSE-snes9x.txt", "NOTICE.txt", "LICENSE-a-b_c.txt", "LICENSE-Nostyra.txt"])
    .map(file => file.label), [
    "Nostyra (GPL-3.0-or-later + additional permissions)",
    "Core sources and notices",
    "a-b_c",
    "snes9x",
  ]);
  assert.deepEqual(licenceFiles([]), []);
});
