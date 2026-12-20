const ANDROID_STORAGE_TREE = "content://com.android.externalstorage.documents/tree/";

/** Android's external storage picker encodes a volume and path in the tree ID. */
export function romFolderLabel(path: string): string {
  if (path.startsWith("nostyra-folder://")) {
    const fallback = "Files folder " + path.slice(-6);
    try {
      return localStorage.getItem(path) || fallback;
    } catch {
      return fallback;
    }
  }
  if (!path.startsWith(ANDROID_STORAGE_TREE)) return path;
  try {
    const treeId = decodeURIComponent(path.slice(ANDROID_STORAGE_TREE.length));
    return treeId.replace(/^primary:/, "") || "Internal storage";
  } catch {
    return path;
  }
}

/** The mobile scanner emits one "root: reason" line per unavailable folder. */
export function scanErrorLabels(error: string): string {
  return error.replace(/^nostyra-folder:\/\/[\da-f-]+(?=: )/gim, romFolderLabel);
}
