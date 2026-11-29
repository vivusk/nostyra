// node --test: collapsed Cores / BIOS row status summaries.
import assert from "node:assert/strict";
import { test } from "node:test";
import { biosStatusSummary, coreStatusSummary } from "./settings-status-summary.ts";

const core = { installed: false, version: null, downloadPercent: null, downloading: false };

test("core: not installed", () => {
  assert.deepEqual(coreStatusSummary(core), { label: "Not installed", warning: false });
});

test("core: installed with version", () => {
  assert.deepEqual(coreStatusSummary({ ...core, installed: true, version: "1.2.3" }), {
    label: "Installed · 1.2.3",
    warning: false,
  });
});

test("core: installed manually (no version)", () => {
  assert.deepEqual(coreStatusSummary({ ...core, installed: true }), { label: "Installed (manual)", warning: false });
});

test("core: downloading with and without percent", () => {
  assert.deepEqual(coreStatusSummary({ ...core, installed: true, downloading: true, downloadPercent: 42 }), {
    label: "Downloading… 42%",
    warning: false,
  });
  assert.deepEqual(coreStatusSummary({ ...core, downloading: true }), { label: "Downloading…", warning: false });
});

const noReal = [{ fileName: null }];
const real = [{ fileName: "bios.bin" }, { fileName: null }];

test("bios: HLE without files is not a warning", () => {
  assert.deepEqual(biosStatusSummary({ hleFallback: true, regions: noReal, files: [] }), { label: "HLE", warning: false });
});

test("bios: real BIOS", () => {
  const files = [{ valid: true, warning: null }];
  assert.deepEqual(biosStatusSummary({ hleFallback: false, regions: real, files }), {
    label: "Real BIOS",
    warning: false,
  });
});

test("bios: missing without HLE is a warning", () => {
  assert.deepEqual(biosStatusSummary({ hleFallback: false, regions: noReal, files: [] }), {
    label: "BIOS missing",
    warning: true,
  });
});

test("bios: real BIOS with an invalid file", () => {
  const files = [{ valid: true, warning: null }, { valid: false, warning: null }];
  assert.deepEqual(biosStatusSummary({ hleFallback: false, regions: real, files }), {
    label: "Real BIOS · invalid file",
    warning: true,
  });
});

test("bios: real BIOS with a file warning", () => {
  const files = [{ valid: true, warning: "Region mismatch" }];
  assert.deepEqual(biosStatusSummary({ hleFallback: false, regions: real, files }), {
    label: "Real BIOS · warning",
    warning: true,
  });
});

test("bios: HLE with an invalid file", () => {
  const files = [{ valid: false, warning: null }];
  assert.deepEqual(biosStatusSummary({ hleFallback: true, regions: noReal, files }), {
    label: "HLE · invalid file",
    warning: true,
  });
});
