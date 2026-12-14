export const UNTITLED_KEY_PREFIX = "untitled:";

export function isUntitledKey(path: string): boolean {
  return path.startsWith(UNTITLED_KEY_PREFIX);
}

/** Preserve untitled keys and Unix spelling; match Explorer's Windows/UNC lexical identity. */
export function documentPathKey(path: string): string {
  if (isUntitledKey(path)) return path;
  if (/^(?:[a-z]:[\\/]|\\\\|\/\/)/i.test(path)) {
    return path
      .replace(/^(?:\\\\|\/\/)\?[\\/]UNC[\\/]/i, "//")
      .replace(/^(?:\\\\|\/\/)\?[\\/]/, "")
      .replace(/\\/g, "/")
      .replace(/\/+$/, "")
      .toLowerCase();
  }
  return path.replace(/\/+$/, "") || "/";
}

/** Check segment-boundary containment using canonical path identity (case-aware per platform root). */
export function pathContainedInRoot(path: string, root: string): boolean {
  if (!path || !root || isUntitledKey(path) || isUntitledKey(root)) return false;
  const pathKey = documentPathKey(path);
  const rootKey = documentPathKey(root);
  if (rootKey === "/") return pathKey.startsWith("/");
  return pathKey === rootKey || pathKey.startsWith(rootKey + "/");
}

/** Join a display root path and a root-relative path while preserving display case. */
export function joinRootPath(root: string, relative: string): string {
  const cleanRoot = root.replace(/\\/g, "/").replace(/\/+$/, "");
  const cleanRel = relative.replace(/\\/g, "/").replace(/^\/+/, "");
  if (!cleanRel) return cleanRoot || "/";
  if (!cleanRoot) return "/" + cleanRel;
  return `${cleanRoot}/${cleanRel}`;
}
