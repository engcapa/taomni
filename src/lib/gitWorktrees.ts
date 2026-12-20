import { invoke } from "@tauri-apps/api/core";

export interface GitWorktree {
  path: string;
  branch: string | null;
  head: string | null;
  main: boolean;
  current: boolean;
  bare: boolean;
  locked: string | null;
  prunable: string | null;
}

export type WorktreeAction =
  | { kind: "add"; path: string; revision: string; branch: string | null; detached: boolean }
  | { kind: "move"; target: GitWorktree; destination: string }
  | { kind: "lock" | "unlock" | "remove"; target: GitWorktree };

export function gitListWorktrees(repoRoot: string) {
  return invoke<GitWorktree[]>("git_list_worktrees", { repoRoot });
}

export function gitUpdateWorktree(repoRoot: string, action: WorktreeAction) {
  return invoke<void>("git_update_worktree", { repoRoot, action });
}
