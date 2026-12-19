import assert from "node:assert/strict";
import { test } from "node:test";
import { romFolderLabel } from "./rom-folder-label.ts";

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
