// node --test: the shared core choice file.
import assert from "node:assert/strict";
import { test } from "node:test";
import { coreChoicePath, coreChoiceText, parseCoreChoice } from "./core-choice-file.ts";

test("what is written can be read, by the desktop's rules", () => {
  assert.equal(coreChoicePath("snes"), "config/core-choices/snes.json");
  assert.equal(coreChoiceText("nostyra_snes"), '{"core":"nostyra_snes"}');
  assert.equal(parseCoreChoice(coreChoiceText("nostyra_snes")), "nostyra_snes");
  assert.equal(parseCoreChoice('{"core":"pcsx-rearmed","later":1}'), "pcsx-rearmed");
});

test("nothing chosen and damaged files count as no choice", () => {
  for (const text of [null, "", "{", "null", "[]", '{"core":5}', '{"core":""}', '{"core":"../x"}', `{"core":"a"}${" ".repeat(5000)}`]) {
    assert.equal(parseCoreChoice(text), null, String(text).slice(0, 20));
  }
});
