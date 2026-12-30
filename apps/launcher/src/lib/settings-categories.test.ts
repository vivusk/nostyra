// node --test: Settings categories gating and which category opens.
import assert from "node:assert/strict";
import { test } from "node:test";
import { orderedSections, resolveSettingsCategory, settingsCategories, type SettingsCapabilities } from "./settings-categories.ts";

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

test("desktop shows all four categories with every section in order", () => {
  assert.deepEqual(
    settingsCategories(desktop).map((c) => [c.id, c.sections]),
    [
      ["library", ["rom-folders", "artwork"]],
      ["gameplay", ["gameplay-defaults", "controls", "cores", "bios"]],
      ["online", ["achievements", "cloud-saves", "netplay"]],
      ["app", ["data-folder", "updates", "about"]],
    ],
  );
  // Core downloads stay, whatever there is to choose.
  assert.deepEqual(settingsCategories(desktop, false, true), settingsCategories(desktop));
});

test("web hides Online and the capability-gated sections", () => {
  const gameplay = settingsCategories(web).find((c) => c.id === "gameplay")?.sections;
  assert.deepEqual(gameplay, ["gameplay-defaults", "controls", "cores", "bios"], "a choice of cores, but no downloads");
  assert.deepEqual(
    settingsCategories(web, false, true).map((c) => [c.id, c.sections]),
    [
      ["library", ["rom-folders", "artwork"]],
      ["gameplay", ["gameplay-defaults", "controls", "bios"]],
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
      ["gameplay", ["touch-controls", "graphics", "cores"]],
      ["online", ["achievements", "cloud-saves"]],
      ["app", ["about"]],
    ],
  );
  assert.equal(resolveSettingsCategory("gameplay", "online", categories), "gameplay");
});

test("a mobile app with one core per system has no choice of cores under Gameplay", () => {
  const categories = settingsCategories(desktop, true, true);
  assert.deepEqual(categories.find((c) => c.id === "gameplay")?.sections, ["touch-controls", "graphics"]);
});

test("a section that a link asks for comes first", () => {
  const gameplay = settingsCategories(desktop).find((c) => c.id === "gameplay");
  assert.deepEqual(orderedSections(gameplay, "bios"), ["bios", "gameplay-defaults", "controls", "cores"]);
  assert.deepEqual(orderedSections(gameplay), gameplay?.sections);
  assert.deepEqual(orderedSections(gameplay, "about"), gameplay?.sections);
});

test("Emulation, remembered from an older version, opens the first category", () => {
  assert.equal(resolveSettingsCategory(null, "emulation", settingsCategories(desktop)), "library");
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
