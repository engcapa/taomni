import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { GitWorktree } from "../../../lib/gitWorktrees";
import { WorktreesView } from "./WorktreesView";

const mocks = vi.hoisted(() => ({
  list: vi.fn(),
  update: vi.fn(),
  notify: vi.fn(),
  confirm: vi.fn(),
  open: vi.fn(),
  copy: vi.fn(),
}));

vi.mock("../../../lib/gitWorktrees", () => ({ gitListWorktrees: mocks.list, gitUpdateWorktree: mocks.update }));
vi.mock("../../../lib/gitRefresh", () => ({ notifyGitRepoChanged: mocks.notify }));
vi.mock("../../../lib/appDialogs", () => ({ confirmAppDialog: mocks.confirm }));
vi.mock("../../../lib/explorer/openExplorer", () => ({ openExplorer: mocks.open }));
vi.mock("../../../lib/clipboard", () => ({ writeText: mocks.copy }));

const main: GitWorktree = {
  path: "/repo", branch: "main", main: true, current: true, head: "1234567890abcdef",
  prunable: null, locked: null, bare: false,
};
const linked: GitWorktree = { ...main, path: "/linked tree", branch: "topic", main: false, current: false };
const props = { repoRoot: main.path, branches: ["main", "topic"], active: true, busy: false };
function control(name: string) {
  return screen.getByTestId(`git-worktree-${name}`);
}
function fill(name: string, value: string) {
  fireEvent.change(control(name), { target: { value } });
}

beforeEach(() => {
  vi.resetAllMocks();
  mocks.list.mockResolvedValue([main, linked]);
  mocks.update.mockResolvedValue(undefined);
  mocks.copy.mockResolvedValue(undefined);
  mocks.open.mockResolvedValue("explorer");
});
afterEach(cleanup);

describe("WorktreesView", () => {
  it("ignores a stale response after deactivation and retries a failed list", async () => {
    let release!: (rows: GitWorktree[]) => void;
    mocks.list.mockReturnValueOnce(new Promise(resolve => { release = resolve; }))
      .mockRejectedValueOnce(new Error("Unavailable"));
    const { rerender } = render(<WorktreesView {...props} />);
    rerender(<WorktreesView {...props} active={false} />);
    rerender(<WorktreesView {...props} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("Unavailable");
    fireEvent.click(screen.getByText("Retry"));
    expect(await screen.findByText("topic")).toBeVisible();
    await act(async () => release([main]));
    expect(screen.getByText("topic")).toBeVisible();
  });

  it("routes open, copy, keyboard navigation and locking to the selected path", async () => {
    render(<WorktreesView {...props} />);
    const rows = await screen.findAllByTestId("git-worktree-row");
    expect(screen.queryByTestId("git-worktree-remove")).toBeNull();
    fireEvent.keyDown(rows[0]!, { key: "End" });
    expect(rows[1]).toHaveFocus();
    fireEvent.keyDown(rows[1]!, { key: "Enter" });
    expect(mocks.open).toHaveBeenCalledWith(linked.path);
    fireEvent.click(control("copy"));
    expect(await screen.findByText("Copied worktree path")).toBeVisible();
    expect(mocks.copy).toHaveBeenCalledWith(linked.path);
    mocks.list.mockResolvedValue([main, { ...linked, locked: "" }]);
    fireEvent.click(control("lock"));
    expect(await screen.findByText("Locked")).toBeVisible();
    expect(mocks.update).toHaveBeenCalledWith(main.path, { kind: "lock", target: linked });
    expect(screen.queryByTestId("git-worktree-move")).toBeNull();
    expect(screen.queryByTestId("git-worktree-remove")).toBeNull();
    expect(control("unlock")).toBeEnabled();
  });

  it("keeps the original prune target after selection changes and honors cancellation", async () => {
    const missing = { ...linked, prunable: "missing" };
    mocks.list.mockResolvedValue([main, missing]);
    mocks.confirm.mockResolvedValueOnce(false);
    render(<WorktreesView {...props} />);
    fireEvent.click(await screen.findByText("topic"));
    expect(screen.queryByTestId("git-worktree-open")).toBeNull();
    fireEvent.click(control("remove"));
    await act(async () => {});
    expect(mocks.update).not.toHaveBeenCalled();
    let finish!: (answer: boolean) => void;
    mocks.confirm.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
    fireEvent.keyDown(screen.getAllByTestId("git-worktree-row")[1]!, { key: "Delete" });
    expect(mocks.confirm).toHaveBeenLastCalledWith(expect.objectContaining({
      danger: true, message: expect.stringContaining(missing.path),
    }));
    fireEvent.click(screen.getByText("main"));
    await act(async () => finish(true));
    expect(mocks.update).toHaveBeenCalledExactlyOnceWith(main.path, { kind: "remove", target: missing });
    expect(mocks.notify).toHaveBeenCalledWith(main.path);
  });

  it.each([
    ["Existing local branch", "branch", "topic", false],
    ["Detached HEAD", "revision", "v1.0", true],
  ] as const)("supports %s and preserves input through errors", async (label, field, value, detached) => {
    mocks.update.mockRejectedValueOnce(new Error("Directory occupied"));
    render(<WorktreesView {...props} />);
    await screen.findByText("main");
    fireEvent.click(control("add"));
    fireEvent.click(screen.getByLabelText(label));
    fill("directory", "../path with spaces");
    fill(field, value);
    fireEvent.keyDown(control(field), { key: "Escape", isComposing: true });
    expect(control("form")).toBeVisible();
    fireEvent.click(control("submit"));
    expect(await screen.findByRole("alert")).toHaveTextContent("Directory occupied");
    expect(control(field)).toHaveValue(value);
    expect(mocks.update).toHaveBeenCalledWith(main.path, {
      kind: "add", path: "../path with spaces", revision: value, branch: null, detached,
    });
    expect(mocks.notify).not.toHaveBeenCalled();
    fill("directory", "../another");
    fireEvent.click(control("submit"));
    await waitFor(() => expect(mocks.notify).toHaveBeenCalledTimes(1));
    expect(screen.queryByTestId("git-worktree-form")).toBeNull();
  });

  it("rejects duplicate submits and selects the newly created branch after refreshing", async () => {
    mocks.list.mockResolvedValueOnce([main]);
    let finish!: () => void;
    mocks.update.mockReturnValueOnce(new Promise<void>(resolve => { finish = resolve; }));
    render(<WorktreesView {...props} />);
    await screen.findByText("main");
    fireEvent.click(control("add"));
    expect(control("submit")).toBeDisabled();
    fill("directory", linked.path);
    fill("branch", linked.branch!);
    fireEvent.click(control("submit"));
    expect(control("submit")).toBeDisabled();
    fireEvent.submit(control("form"));
    expect(mocks.update).toHaveBeenCalledExactlyOnceWith(main.path, {
      kind: "add", path: linked.path, branch: linked.branch, revision: "HEAD", detached: false,
    });
    await act(async () => finish());
    expect(screen.getByText("topic").closest("button")).toHaveAttribute("aria-pressed", "true");
  });
});
