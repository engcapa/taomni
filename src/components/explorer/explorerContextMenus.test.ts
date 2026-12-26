import { expect, it, vi } from "vitest";
import type { FileEntry, FileType } from "../../lib/sftp";
import { explorerItemMenu } from "./explorerContextMenus";
import type { ExplorerOperations } from "./useExplorerOperations";

function menu(types: FileType[], busy = false) {
  const entries: FileEntry[] = types.map((fileType, i) => ({
    name: String(i), path: `/src/${i}`, fileType, size: 1, mode: 0o644, isHidden: false, mtime: 0,
  }));
  const send = vi.fn();
  const items = explorerItemMenu(entries, "/src", { busy } as ExplorerOperations,
    (_, en) => en, vi.fn(), vi.fn(), undefined, send);
  return { action: items.find((item) => item.testId === "explorer-context-send-sftp"), send };
}

it.each<{ types: FileType[] }>([
  { types: ["file"] },
  { types: ["file", "file"] },
  { types: ["dir", "file"] },
  { types: ["dir", "dir"] },
])("sends the exact selection of $types in list order", ({ types }) => {
  const { action, send } = menu(types);
  expect(action?.disabled).toBe(false);
  expect(send).not.toHaveBeenCalled();
  action?.onClick?.();
  expect(send).toHaveBeenCalledExactlyOnceWith(types.map((_, i) => `/src/${i}`));
});

it("does not offer partial uploads of unsupported selections or allow sending when busy", () => {
  expect(menu([]).action).toBeUndefined();
  expect(menu(["file", "symlink"]).action).toBeUndefined();
  expect(menu(["dir", "fifo"]).action).toBeUndefined();
  expect(menu(["file"], true).action?.disabled).toBe(true);
});
