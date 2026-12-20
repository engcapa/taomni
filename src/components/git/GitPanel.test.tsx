import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "../../stores/appStore";
import { GitPanel } from "./GitPanel";
import type { GitLogEntry, GitOperationState, GitSnapshot } from "../../lib/git";
import { notifyGitRepoChanged, subscribeGitRepoRefresh } from "../../lib/gitRefresh";
import * as clipboard from "../../lib/clipboard";

const gitMocks = vi.hoisted(() => {
  const settings = {
    userName: null,
    userEmail: null,
    httpProxy: null,
    httpsProxy: null,
    pullRebase: null,
    pushDefault: null,
    coreAutocrlf: null,
    coreFilemode: null,
    commitGpgsign: null,
  };

  const snapshot: GitSnapshot = {
    repoRoot: "D:\\repo",
    currentBranch: "main",
    headOid: "abc123",
    detached: false,
    upstream: null,
    ahead: 0,
    behind: 0,
    changes: [],
    remotes: [],
    branches: [
      {
        name: "main",
        fullName: "main",
        current: true,
        remote: false,
        upstream: null,
        oid: "abc123",
        subject: "Initial commit",
      },
    ],
    stashes: [],
    tags: [],
    settings,
  };

  return {
    gitSnapshot: vi.fn(async () => snapshot),
    gitOperationState: vi.fn(async (): Promise<GitOperationState> => ({ kind: "none", conflictedPaths: [] })),
    gitRepoName: vi.fn(() => "repo"),
    gitChangeLabel: vi.fn((change: { status: string }) => change.status),
    selectedRemote: vi.fn(() => null),
    gitBlobPair: vi.fn(),
    gitCommitFiles: vi.fn(async () => []),
    gitLog: vi.fn(async (): Promise<GitLogEntry[]> => []),
    gitCheckoutBranch: vi.fn(),
    gitCherryPick: vi.fn(),
    gitOperationContinue: vi.fn(),
    gitOperationAbort: vi.fn(),
    gitRebaseSkip: vi.fn(),
    gitResolveConflict: vi.fn(),
    gitCleanUntracked: vi.fn(),
    gitCommit: vi.fn(),
    gitCreateBranch: vi.fn(),
    gitDeleteBranch: vi.fn(),
    gitDeleteRemote: vi.fn(),
    gitDiscard: vi.fn(),
    gitFetch: vi.fn(),
    gitMergeBranch: vi.fn(),
    gitRenameBranch: vi.fn(),
    gitSetUpstream: vi.fn(),
    gitCreateTag: vi.fn(),
    gitDeleteTag: vi.fn(),
    gitPushTag: vi.fn(),
    gitCheckoutTag: vi.fn(),
    gitPull: vi.fn(),
    gitPush: vi.fn(),
    gitReset: vi.fn(),
    gitRevert: vi.fn(),
    gitSaveRemoteAuth: vi.fn(),
    gitSaveSettings: vi.fn(),
    gitSetRemote: vi.fn(),
    gitStage: vi.fn(),
    gitStashApply: vi.fn(),
    gitStashDrop: vi.fn(),
    gitStashSave: vi.fn(),
    gitStashShow: vi.fn(),
    gitUnstage: vi.fn(),
  };
});

vi.mock("../../lib/git", () => ({
  ...gitMocks,
  GIT_REF_WORKTREE: ":WORKTREE",
}));

describe("GitPanel", () => {
  it("keeps every Git tab in the sidebar and navigates from Tags to Worktrees", async () => {
    render(<GitPanel compact embedded repoRoot="D:\\repo" />);
    await waitFor(() => expect(gitMocks.gitSnapshot).toHaveBeenCalled());
    expect(screen.getAllByRole("tab").map(tab => tab.dataset.gitView)).toEqual([
      "changes", "log", "branches", "tags", "worktrees", "stash", "settings",
    ]);
    const tags = screen.getByTestId("git-tags-tab");
    fireEvent.click(tags);
    expect(screen.getByTestId("git-tags-view")).toBeVisible();
    fireEvent.keyDown(tags, { key: "ArrowRight", isComposing: true });
    expect(tags).toHaveAttribute("aria-selected", "true");
    fireEvent.keyDown(tags, { key: "ArrowRight" });
    expect(screen.getByTestId("git-worktrees-tab")).toHaveFocus();
    expect(screen.getByTestId("git-worktrees-view")).toBeVisible();
    fireEvent.keyDown(screen.getByTestId("git-worktrees-tab"), { key: "End" });
    expect(screen.getByTestId("git-settings-tab")).toHaveAttribute("aria-selected", "true");
  });

  beforeEach(() => {
    window.localStorage.clear();
    useAppStore.setState({
      uiFontFamily: "Inter",
      uiFontSize: 12,
      statusMessage: "Ready",
    });
    gitMocks.gitSnapshot.mockClear();
    gitMocks.gitOperationState.mockClear();
    gitMocks.gitCommitFiles.mockClear();
    gitMocks.gitCommitFiles.mockResolvedValue([]);
    gitMocks.gitLog.mockClear();
    gitMocks.gitLog.mockResolvedValue([]);
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("provides file actions in single-repository Changes", async () => {
    const initial = await gitMocks.gitSnapshot();
    gitMocks.gitSnapshot.mockResolvedValueOnce({ ...initial, changes: [{
      path: "src/renamed.ts", oldPath: "src/old.ts", status: "renamed",
      staged: false, unstaged: true, conflict: false,
    }] });
    const writeText = vi.spyOn(clipboard, "writeText").mockResolvedValue();
    render(<GitPanel repoRoot="/repo" />);
    fireEvent.contextMenu(await screen.findByText("renamed.ts"));
    expect(screen.getByTestId("git-file-reveal")).toBeInTheDocument();
    expect(screen.getByTestId("git-file-open-terminal")).toBeInTheDocument();
    fireEvent.click(screen.getByTestId("git-file-copy-path"));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("/repo/src/renamed.ts"));
  });

  it("has one Tree/Flat switch and retains its toggle state", async () => {
    render(<GitPanel repoRoot="/repo" />);
    const toggle = await screen.findByTestId("git-changes-tree-toggle");
    expect(screen.getAllByRole("button", { name: toggle.getAttribute("aria-label")! })).toHaveLength(1);
    const original = toggle.getAttribute("data-tree-mode");
    fireEvent.click(toggle);
    expect(toggle.getAttribute("data-tree-mode")).not.toBe(original);
    expect(screen.getAllByRole("button", { name: toggle.getAttribute("aria-label")! })).toHaveLength(1);
    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("data-tree-mode", original);
  });

  it("delivers repo refresh events to subscribers", () => {
    const listener = vi.fn();
    const unsubscribe = subscribeGitRepoRefresh(listener);

    notifyGitRepoChanged("D:\\repo");

    expect(listener).toHaveBeenCalledWith("D:\\repo", expect.any(Number));
    unsubscribe();
  });

  it("uses Ctrl plus/minus/zero to adjust global UI font size while the Git panel is active", async () => {
    render(<GitPanel repoRoot="D:\\repo" />);

    await waitFor(() => expect(gitMocks.gitSnapshot).toHaveBeenCalled());

    fireEvent.keyDown(window, { key: "=", code: "Equal", ctrlKey: true });
    expect(useAppStore.getState().uiFontSize).toBe(13);
    expect(window.localStorage.getItem("taomni.uiFontSize")).toBe("13");

    fireEvent.keyDown(window, { key: "-", code: "Minus", ctrlKey: true });
    expect(useAppStore.getState().uiFontSize).toBe(12);

    fireEvent.keyDown(window, { key: "+", code: "Equal", ctrlKey: true });
    expect(useAppStore.getState().uiFontSize).toBe(13);

    fireEvent.keyDown(window, { key: "0", code: "Digit0", ctrlKey: true });
    expect(useAppStore.getState().uiFontSize).toBe(12);
    expect(window.localStorage.getItem("taomni.uiFontSize")).toBe("12");
  });

  it("uses Ctrl wheel to adjust global UI font size inside the Git panel", async () => {
    render(<GitPanel repoRoot="D:\\repo" />);

    await waitFor(() => expect(gitMocks.gitSnapshot).toHaveBeenCalled());
    const panel = screen.getByTestId("git-panel");

    fireEvent.wheel(panel, { ctrlKey: true, deltaY: -100 });
    expect(useAppStore.getState().uiFontSize).toBe(13);

    fireEvent.wheel(panel, { ctrlKey: true, deltaY: 100 });
    expect(useAppStore.getState().uiFontSize).toBe(12);
  });

  it("drops a late snapshot for the previous repository after repoRoot switches (ED-PARITY-008)", async () => {
    const base = await gitMocks.gitSnapshot();
    let releaseA!: (value: GitSnapshot) => void;
    const lateA = new Promise<GitSnapshot>((resolve) => { releaseA = resolve; });
    gitMocks.gitSnapshot.mockImplementation(((repoRoot: string) => (
      repoRoot === "/fx/repo-a"
        ? lateA
        : Promise.resolve({ ...base, repoRoot, currentBranch: "branch-of-b" })
    )) as unknown as () => Promise<GitSnapshot>);
    const { rerender } = render(<GitPanel repoRoot="/fx/repo-a" />);
    rerender(<GitPanel repoRoot="/fx/repo-b" />);
    await waitFor(() => expect(screen.getAllByText("branch-of-b").length).toBeGreaterThan(0));

    await act(async () => { releaseA({ ...base, repoRoot: "/fx/repo-a", currentBranch: "branch-of-a" }); });

    expect(screen.queryByText("branch-of-a")).toBeNull();
    expect(screen.getAllByText("branch-of-b").length).toBeGreaterThan(0);
    gitMocks.gitSnapshot.mockImplementation(async () => base);
  });

  it("labels the header as workspace Git when embedded in the multi-repo manager", async () => {
    render(
      <GitPanel
        repoRoot="D:\\repo"
        workspaceHeader={{
          title: "Code Workspace",
          summary: "3 repositories · 1 changed files",
          selectedRepoName: "repo",
          selectedRepoRoot: "D:\\repo",
        }}
        changesView={<div>Workspace changes body</div>}
      />,
    );

    await waitFor(() => expect(gitMocks.gitSnapshot).toHaveBeenCalled());
    expect(screen.getByText("Workspace Git · Code Workspace")).toBeInTheDocument();
    expect(screen.getByText("Repository detail")).toBeInTheDocument();
    expect(screen.queryByText("Git · repo")).not.toBeInTheDocument();
  });

  it("keeps current repository settings as the default and can switch to aggregate settings", async () => {
    render(
      <GitPanel
        repoRoot="D:\\repo"
        workspaceSettingsAggregateView={(showCurrent) => (
          <div>
            <div>Aggregate settings body</div>
            <button type="button" onClick={showCurrent}>Back to current</button>
          </div>
        )}
      />,
    );

    await waitFor(() => expect(gitMocks.gitSnapshot).toHaveBeenCalled());
    fireEvent.click(screen.getByRole("tab", { name: "settings" }));

    expect(screen.getByText("Repository config")).toBeInTheDocument();
    expect(screen.queryByText("Aggregate settings body")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Aggregate" }));
    expect(screen.getByText("Aggregate settings body")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Back to current" }));
    expect(screen.getByText("Repository config")).toBeInTheDocument();
  });

  it("keeps the visited log view mounted across Git sub-tab switches", async () => {
    gitMocks.gitLog.mockResolvedValue([
      {
        oid: "abc123",
        shortOid: "abc123",
        parents: [],
        authorName: "Ada",
        authorEmail: "ada@example.com",
        date: "2026-06-30T10:00:00Z",
        subject: "Initial commit",
        body: "",
        refs: [],
      },
    ]);

    render(<GitPanel repoRoot="D:\\repo" />);

    await waitFor(() => expect(gitMocks.gitSnapshot).toHaveBeenCalledTimes(1));
    fireEvent.click(screen.getByRole("tab", { name: "log" }));
    await waitFor(() => expect(gitMocks.gitLog).toHaveBeenCalledTimes(1));

    fireEvent.click(screen.getByRole("tab", { name: "changes" }));
    fireEvent.click(screen.getByRole("tab", { name: "log" }));

    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(gitMocks.gitLog).toHaveBeenCalledTimes(1);
  });

  it("refreshes when the same repository publishes a Git refresh revision", async () => {
    render(<GitPanel repoRoot="/repo" />);

    await waitFor(() => expect(gitMocks.gitSnapshot).toHaveBeenCalledTimes(1));
    act(() => {
      notifyGitRepoChanged("/other");
    });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(gitMocks.gitSnapshot).toHaveBeenCalledTimes(1);

    act(() => {
      notifyGitRepoChanged("/repo");
    });
    await waitFor(() => expect(gitMocks.gitSnapshot).toHaveBeenCalledTimes(2));
  });

  it("does not refresh the repository snapshot when selecting a branch", async () => {
    const snapshotWithBranches: GitSnapshot = {
      repoRoot: "D:\\repo",
      currentBranch: "main",
      headOid: "abc123",
      detached: false,
      upstream: null,
      ahead: 0,
      behind: 0,
      changes: [],
      remotes: [],
      branches: [
        {
          name: "main",
          fullName: "main",
          current: true,
          remote: false,
          upstream: null,
          oid: "abc123",
          subject: "Initial commit",
        },
        {
          name: "feature",
          fullName: "feature",
          current: false,
          remote: false,
          upstream: null,
          oid: "def456",
          subject: "Feature work",
        },
      ],
      stashes: [],
      tags: [],
      settings: {
        userName: null,
        userEmail: null,
        httpProxy: null,
        httpsProxy: null,
        pullRebase: null,
        pushDefault: null,
        coreAutocrlf: null,
        coreFilemode: null,
        commitGpgsign: null,
      },
    };
    gitMocks.gitSnapshot.mockResolvedValueOnce(snapshotWithBranches);

    render(<GitPanel repoRoot="D:\\repo" />);

    await waitFor(() => expect(gitMocks.gitSnapshot).toHaveBeenCalledTimes(1));
    fireEvent.click(screen.getByRole("tab", { name: "branches" }));
    // Feature appears in both Recent and Local sections; pick one row.
    const featureRows = await screen.findAllByTestId("git-branch-row");
    const feature = featureRows.find((row) => row.getAttribute("data-branch") === "feature");
    expect(feature).toBeTruthy();
    fireEvent.click(feature!);

    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(gitMocks.gitSnapshot).toHaveBeenCalledTimes(1);
  });

  it("shows collapsible recent/local/remote sections and opens branch context menu", async () => {
    const snapshotWithBranches: GitSnapshot = {
      repoRoot: "D:\\repo",
      currentBranch: "main",
      headOid: "abc123",
      detached: false,
      upstream: null,
      ahead: 0,
      behind: 0,
      changes: [],
      remotes: [],
      branches: [
        {
          name: "main",
          fullName: "refs/heads/main",
          current: true,
          remote: false,
          upstream: null,
          oid: "abc123",
          subject: "Initial commit",
          date: "2024-01-01T00:00:00Z",
        },
        {
          name: "feature",
          fullName: "refs/heads/feature",
          current: false,
          remote: false,
          upstream: null,
          oid: "def456",
          subject: "Feature work",
          date: "2025-06-01T00:00:00Z",
        },
        {
          name: "origin/main",
          fullName: "refs/remotes/origin/main",
          current: false,
          remote: true,
          upstream: null,
          oid: "abc123",
          subject: "Initial commit",
          date: "2024-01-01T00:00:00Z",
        },
      ],
      stashes: [],
      tags: [
        {
          name: "v1.0.0",
          oid: "abc123",
          subject: "release",
          annotated: true,
          date: "2025-01-01T00:00:00Z",
        },
      ],
      settings: {
        userName: null,
        userEmail: null,
        httpProxy: null,
        httpsProxy: null,
        pullRebase: null,
        pushDefault: null,
        coreAutocrlf: null,
        coreFilemode: null,
        commitGpgsign: null,
      },
    };
    gitMocks.gitSnapshot.mockResolvedValue(snapshotWithBranches);

    render(<GitPanel repoRoot="D:\\repo" />);
    await waitFor(() => expect(gitMocks.gitSnapshot).toHaveBeenCalled());

    fireEvent.click(screen.getByRole("tab", { name: "branches" }));
    expect(await screen.findByTestId("git-branch-section-recent")).toBeInTheDocument();
    expect(screen.getByTestId("git-branch-section-local")).toBeInTheDocument();
    expect(screen.getByTestId("git-branch-section-remote")).toBeInTheDocument();

    // Collapse Local via the section header (first button in the section).
    const localSection = screen.getByTestId("git-branch-section-local");
    fireEvent.click(within(localSection).getAllByRole("button")[0]!);
    expect(within(localSection).queryByTestId("git-branch-row")).not.toBeInTheDocument();

    // Context menu on a feature row (still visible under Recent).
    const featureRow = screen.getAllByTestId("git-branch-row").find((row) => row.getAttribute("data-branch") === "feature");
    expect(featureRow).toBeTruthy();
    fireEvent.contextMenu(featureRow!);
    const branchMenu = await screen.findByTestId("context-menu");
    expect(within(branchMenu).getByText("Checkout")).toBeInTheDocument();
    expect(within(branchMenu).getByText("Merge into current")).toBeInTheDocument();
    expect(within(branchMenu).getByText("Copy name")).toBeInTheDocument();
    fireEvent.keyDown(document, { key: "Escape" });
    await waitFor(() => expect(screen.queryByTestId("context-menu")).not.toBeInTheDocument());

    fireEvent.click(screen.getByRole("tab", { name: "tags" }));
    expect(await screen.findByTestId("git-tag-section-recent")).toBeInTheDocument();
    expect(screen.getByTestId("git-tag-section-all")).toBeInTheDocument();
    fireEvent.contextMenu(screen.getAllByTestId("git-tag-row")[0]!);
    const tagMenu = await screen.findByTestId("context-menu");
    expect(within(tagMenu).getByText("Delete…")).toBeInTheDocument();
  });
});
