// node --test: select options and texts of the core chosen per system.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  coreSelectChoices,
  detailFallbackText,
  experimentalCoreText,
  fallbackNoticeText,
  keptStatesText,
  offersCores,
  otherCoreStatesText,
  plainCoreName,
  selectedCoreId,
  unavailableCoreText,
} from "./core-choice-text.ts";

const snes9x = { coreId: "snes9x", displayName: "Snes9x", isDefault: false, experimental: false, available: true };
const own = { coreId: "nostyra_snes", displayName: "Nostyra SNES", isDefault: true, experimental: true, available: true };
const never = {
  systemId: "snes",
  systemName: "Super Nintendo",
  storedCoreId: null,
  effectiveCoreId: "nostyra_snes",
  unavailable: null,
  options: [own, snes9x],
};

test("never chosen: the default core is selected", () => {
  assert.equal(selectedCoreId(never), "nostyra_snes");
  assert.deepEqual(coreSelectChoices(never), [
    { value: "nostyra_snes", label: "Nostyra SNES (default)", disabled: false },
    { value: "snes9x", label: "Snes9x", disabled: false },
  ]);
  assert.equal(unavailableCoreText(never), undefined);
});

test("missing file: the stored core stays selected, disabled", () => {
  const missing = {
    ...never,
    storedCoreId: "nostyra_snes",
    effectiveCoreId: "snes9x",
    unavailable: { id: "nostyra_snes", displayName: "Nostyra SNES" },
    options: [{ ...own, isDefault: false, available: false }, { ...snes9x, isDefault: true }],
  };
  assert.equal(selectedCoreId(missing), "nostyra_snes");
  assert.deepEqual(coreSelectChoices(missing)[0], {
    value: "nostyra_snes",
    label: "Nostyra SNES — not available",
    disabled: true,
  });
  assert.equal(coreSelectChoices(missing).length, 2);
  assert.equal(
    unavailableCoreText(missing),
    "Chosen: Nostyra SNES — not available on this device. Using Snes9x.",
  );
});

test("a core that is still being tested names the one to turn to", () => {
  assert.equal(
    experimentalCoreText(never),
    "Nostyra SNES is still being tested. If the game does not run, choose Snes9x.",
  );
  assert.equal(experimentalCoreText({ ...never, effectiveCoreId: "snes9x" }), undefined);
  assert.equal(experimentalCoreText({ ...never, options: [own] }), undefined, "nothing to turn to");
});

test("a device with one usable core offers no choice", () => {
  assert.equal(offersCores(never), true);
  assert.equal(offersCores({ ...never, options: [{ ...own, available: false }, snes9x] }), false);
  assert.equal(offersCores(undefined), false);
});

test("Play dialog: states another core has kept", () => {
  assert.equal(
    keptStatesText({ coreName: "Snes9x", count: 1 }),
    "1 save state from Snes9x is kept. Choose that core to use it.",
  );
  assert.equal(
    keptStatesText({ coreName: "Snes9x", count: 3 }),
    "3 save states from Snes9x are kept. Choose that core to use them.",
  );
});

test("unknown stored id: added as a disabled option", () => {
  const unknown = { ...never, storedCoreId: "future", unavailable: { id: "future", displayName: "future" } };
  assert.equal(selectedCoreId(unknown), "future");
  assert.deepEqual(coreSelectChoices(unknown)[2], { value: "future", label: "future — not available", disabled: true });
});

test("Play notice", () => {
  const notice = { systemName: "Super Nintendo", wantedName: "Nostyra SNES", usedName: "Snes9x" };
  assert.equal(
    fallbackNoticeText({ ...notice, reason: "file-missing" }),
    "Nostyra SNES is not available on this device. Playing with Snes9x instead. " +
      "Nostyra SNES save states are kept and will be back when the core is available.",
  );
  assert.equal(
    fallbackNoticeText({ ...notice, reason: "not-for-system" }),
    "Nostyra SNES is not available on this device. Playing with Snes9x instead.",
  );
});

test("core name without the suffix", () => {
  assert.equal(plainCoreName("PCSX ReARMed (libretro)"), "PCSX ReARMed");
  assert.equal(plainCoreName("Nostyra SNES"), "Nostyra SNES");
  assert.equal(plainCoreName(null), null);
});

test("Detail fallback line", () => {
  const fallback = { wantedId: "nostyra_snes", wantedName: "Nostyra SNES", reason: "file-missing" } as const;
  assert.equal(
    detailFallbackText("Snes9x (libretro)", fallback),
    "Playing with Snes9x — Nostyra SNES is not available on this device",
  );
  assert.equal(
    detailFallbackText("Snes9x (libretro)", { wantedId: "future", wantedName: null, reason: "unknown" }),
    "Playing with Snes9x — future is not available on this device",
  );
});

test("states kept by another core", () => {
  assert.equal(
    otherCoreStatesText({ coreName: "Snes9x", count: 3 }, "SNES", never),
    "3 save states from Snes9x are kept. Switch the SNES core in Settings → Emulator cores to use them.",
  );
  assert.equal(
    otherCoreStatesText({ coreName: "Snes9x", count: 1 }, "SNES", undefined),
    "1 save state from Snes9x is kept. Switch the SNES core in Settings → Emulator cores to use it.",
  );
  // A phone app with one core for the system: Settings has nothing to switch.
  assert.equal(
    otherCoreStatesText({ coreName: "Nostyra SNES", count: 1 }, "SNES", null),
    "1 save state from Nostyra SNES is kept. It will be back when the core is available.",
  );
  // The same whether the missing core is still the chosen one or Snes9x was picked since.
  const options = [snes9x, { ...own, available: false }];
  const chosen = { ...never, storedCoreId: "nostyra_snes", unavailable: { id: "nostyra_snes", displayName: "Nostyra SNES" }, options };
  const pickedSince = { ...never, storedCoreId: "snes9x", options };
  for (const choice of [chosen, pickedSince]) {
    assert.equal(
      otherCoreStatesText({ coreName: "Nostyra SNES", count: 2 }, "SNES", choice),
      "2 save states from Nostyra SNES are kept. They will be back when the core is available.",
    );
  }
});
