import assert from "node:assert/strict";
import { test } from "node:test";
import { romFolderLabel, scanErrorLabels } from "./rom-folder-label.ts";

const STORAGE = "content://com.android.externalstorage.documents/tree/";

test("displays readable paths for Android storage trees", () => {
  assert.equal(romFolderLabel(`${STORAGE}primary%3ADocuments%2FMy%20ROMs`), "Documents/My ROMs");
  assert.equal(romFolderLabel(`${STORAGE}primary%3A`), "Internal storage");
  assert.equal(romFolderLabel(`${STORAGE}1234-ABCD%3AROMs`), "1234-ABCD:ROMs");
});

test("keeps paths it cannot interpret", () => {
  for (const path of ["C:\\ROMs", "content://another.provider/tree/9", `${STORAGE}%ZZ`]) {
    assert.equal(romFolderLabel(path), path);
  }
});

test("scan failures identify each Files folder using its Settings label", () => {
  const first = "nostyra-folder://F52AEBB2-F68E-4C23-89E0-0581FC7A1234";
  const second = "nostyra-folder://09024122-E583-4871-B5E2-565BC7234567";
  const original = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  Object.defineProperty(globalThis, "localStorage", {
    configurable: true,
    value: { getItem: (key: string) => key === first ? "My ROMs" : null },
  });
  try {
    assert.equal(scanErrorLabels(`${first}: unavailable\n${second}: denied`),
      "My ROMs: unavailable\nFiles folder 234567: denied");
  } finally {
    if (original) Object.defineProperty(globalThis, "localStorage", original);
    else Reflect.deleteProperty(globalThis, "localStorage");
  }
});
