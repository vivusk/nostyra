// node --test: what Play does with a resume point and the cores of the system.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { ResumeInfo } from "../api/tauri-commands-gameplay.ts";
import { resumeDecision } from "./use-play-game.ts";

const none: ResumeInfo = {
  mode: "ask",
  available: false,
  createdAt: null,
  thumbnailPath: null,
  warnings: [],
  incompatibleReason: null,
  hardcore: false,
};
const point: ResumeInfo = { ...none, available: true, createdAt: 5 };
const oneCore = { canChoose: false, otherStates: false };
const twoCores = { canChoose: true, otherStates: false };
const statesElsewhere = { canChoose: true, otherStates: true };

test("a resume point is offered as the mode says", () => {
  for (const cores of [oneCore, twoCores]) {
    assert.equal(resumeDecision(point, cores), "ask");
    assert.equal(resumeDecision({ ...point, mode: "always" }, cores), "continue");
    assert.equal(resumeDecision({ ...point, mode: "always", warnings: ["sram-newer"] }, cores), "ask");
    assert.equal(resumeDecision({ ...point, mode: "never" }, cores), "fresh");
  }
});

test("without a resume point Play asks for the core where there is a choice", () => {
  assert.equal(resumeDecision(none, oneCore), "fresh");
  assert.equal(resumeDecision(none, twoCores), "ask");
  assert.equal(resumeDecision({ ...none, mode: "never" }, statesElsewhere), "fresh");
  assert.equal(resumeDecision({ ...none, hardcore: true }, statesElsewhere), "fresh");
});

test("always continue: asks only when the progress may be in another core's states", () => {
  assert.equal(resumeDecision({ ...none, mode: "always" }, twoCores), "fresh");
  assert.equal(resumeDecision({ ...none, mode: "always" }, statesElsewhere), "ask");
});
