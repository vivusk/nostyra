// node --test: Settings categories gating and which category opens.
import assert from "node:assert/strict";
import { test } from "node:test";
import { resolveSettingsCategory, settingsCategories, type SettingsCapabilities } from "./settings-categories.ts";

const desktop: SettingsCapabilities = {
  coreDownload: true,
  achievements: true,
  cloudSaves: true,
  netplay: true,
  updateCheck: true,
};
const web: SettingsCapabilities = {
  coreDownload: false,
  achievements: false,
  cloudSaves: false,
  netplay: false,
  updateCheck: false,
};

test("desktop shows all five categories with every section in order", () => {
  assert.deepEqual(
    settingsCategories(desktop).map((c) => [c.id, c.sections]),
    [
      ["library", ["rom-folders", "artwork"]],
      ["emulation", ["cores", "bios"]],
      ["gameplay", ["gameplay-defaults", "controls"]],
      ["online", ["achievements", "cloud-saves", "netplay"]],
      ["app", ["data-folder", "updates", "about"]],
    ],
  );
  // Core downloads stay, whatever there is to choose.
  assert.deepEqual(settingsCategories(desktop, false, true), settingsCategories(desktop));
});

test("web hides Online and the capability-gated sections", () => {
  const cores = settingsCategories(web).find((c) => c.id === "emulation")?.sections;
  assert.deepEqual(cores, ["cores", "bios"], "a choice of cores, but no downloads");
  assert.deepEqual(
    settingsCategories(web, false, true).map((c) => [c.id, c.sections]),
    [
      ["library", ["rom-folders", "artwork"]],
      ["emulation", ["bios"]],
      ["gameplay", ["gameplay-defaults", "controls"]],
      ["app", ["data-folder", "about"]],
    ],
  );
});

test("Android shows only the sections backed by its launcher and game activity", () => {
  const categories = settingsCategories(desktop, true);
  assert.deepEqual(
    categories.map((c) => [c.id, c.sections]),
    [
      ["library", ["rom-folders", "artwork"]],
      ["emulation", ["cores"]],
      ["gameplay", ["touch-controls"]],
      ["online", ["achievements", "cloud-saves"]],
      ["app", ["about"]],
    ],
  );
  assert.equal(resolveSettingsCategory("emulation", "online", categories), "emulation");
  assert.equal(resolveSettingsCategory("gameplay", "online", categories), "gameplay");
});

test("a mobile app with one core per system has no Emulation category", () => {
  const categories = settingsCategories(desktop, true, true);
  assert.deepEqual(categories.map((c) => c.id), ["library", "gameplay", "online", "app"]);
  assert.equal(resolveSettingsCategory("emulation", "online", categories), "online");
  assert.equal(resolveSettingsCategory("emulation", "emulation", categories), "library");
});

test("Online with only netplay holds just netplay", () => {
  const online = settingsCategories({ ...web, netplay: true }).find((c) => c.id === "online");
  assert.deepEqual(online?.sections, ["netplay"]);
});

test("a shown requested category wins over the remembered one", () => {
  assert.equal(resolveSettingsCategory("online", "app", settingsCategories(desktop)), "online");
});

test("a hidden requested category falls back to the remembered one", () => {
  assert.equal(resolveSettingsCategory("online", "gameplay", settingsCategories(web)), "gameplay");
});

test("a junk remembered value falls back to the first category", () => {
  assert.equal(resolveSettingsCategory(undefined, "nonsense", settingsCategories(desktop)), "library");
  assert.equal(resolveSettingsCategory("online", "online", settingsCategories(web)), "library");
});

test("nothing requested or remembered opens Library", () => {
  assert.equal(resolveSettingsCategory(null, null, settingsCategories(web)), "library");
});
