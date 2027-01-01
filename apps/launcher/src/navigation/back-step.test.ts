// node --test: the order in which Android's Back closes things.
import assert from "node:assert/strict";
import { test } from "node:test";
import { nextBackStep } from "./back-step.ts";

const home = { menuOpen: false, dialogOpen: false, canGoBack: false, atHome: true };

test("Back leaves the app from Home only", () => {
  assert.equal(nextBackStep(home), "leave");
  assert.equal(nextBackStep({ ...home, atHome: false }), "home");
});

test("Back returns to the page below before it goes Home", () => {
  assert.equal(nextBackStep({ ...home, atHome: false, canGoBack: true }), "previous");
});

test("Back closes what is open before it leaves a page", () => {
  const detail = { ...home, atHome: false, canGoBack: true };
  assert.equal(nextBackStep({ ...home, dialogOpen: true }), "dialog");
  assert.equal(nextBackStep({ ...detail, dialogOpen: true }), "dialog");
  assert.equal(nextBackStep({ ...detail, menuOpen: true, dialogOpen: true }), "menu");
});
