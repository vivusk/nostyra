import assert from "node:assert/strict";
import { test } from "node:test";
import { baseChoices, coreDefaultsLabel, graphicsHelp, valueLabel } from "./gameplay-config-choices.ts";

test("the default choice names the cores that start with another value", () => {
  const cores = [{ key: "rewind.buffer_mb" as const, core: "Nostyra N64", value: 256 }];
  assert.equal(coreDefaultsLabel("rewind.buffer_mb", 64, cores, []), "Default (64 MB, Nostyra N64: 256 MB)");
  assert.equal(coreDefaultsLabel("video.scaling", "aspect", cores, []), null);
  assert.equal(coreDefaultsLabel("rewind.buffer_mb", 64, [], []), null);
});

test("Graphics goes from low to high and says what High is only where there is one", () => {
  const labels = baseChoices("video.graphics", []).map((value) => valueLabel("video.graphics", value as "low", []));
  assert.deepEqual(labels, ["Low", "Normal", "High"]);
  assert.match(graphicsHelp(true), /High/);
  assert.doesNotMatch(graphicsHelp(false), /High/);
});
