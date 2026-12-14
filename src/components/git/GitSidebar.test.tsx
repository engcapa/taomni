import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { GitProbeResult } from "../../lib/git";
import { GitSidebar } from "./GitSidebar";

const gitMocks = vi.hoisted(() => ({
  gitProbePath: vi.fn(),
}));

vi.mock("../../lib/git", () => ({
  gitProbePath: (...args: unknown[]) => gitMocks.gitProbePath(...args),
}));

vi.mock("./GitPanel", () => ({
  GitPanel: ({ repoRoot }: { repoRoot: string }) => (
    <div data-testid="mock-git-panel" data-repo-root={repoRoot} />
  ),
}));

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (err: unknown) => void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (err: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

beforeEach(() => {
  gitMocks.gitProbePath.mockReset();
});

afterEach(cleanup);

describe("GitSidebar", () => {
  it("tracks repoA -> repoB -> nonRepo transitions and discards stale delayed probes", async () => {
    const probeA = deferred<GitProbeResult>();
    const probeB = deferred<GitProbeResult>();
    const probeNonRepo = deferred<GitProbeResult>();

    gitMocks.gitProbePath.mockImplementation((path: string) => {
      if (path === "/work/repoA") return probeA.promise;
      if (path === "/work/repoB") return probeB.promise;
      return probeNonRepo.promise;
    });

    const { rerender } = render(<GitSidebar active path="/work/repoA" />);
    expect(gitMocks.gitProbePath).toHaveBeenCalledWith("/work/repoA");

    // Switch to repoB before repoA's probe completes.
    rerender(<GitSidebar active path="/work/repoB" />);
    expect(gitMocks.gitProbePath).toHaveBeenCalledWith("/work/repoB");

    await act(async () => {
      probeB.resolve({ gitAvailable: true, isRepo: true, repoRoot: "/work/repoB", path: "/work/repoB", error: null });
      await probeB.promise;
    });

    await waitFor(() => {
      expect(screen.getByTestId("git-sidebar-show")).toBeTruthy();
    });
    fireEvent.click(screen.getByTestId("git-sidebar-show"));
    expect(screen.getByTestId("git-sidebar").getAttribute("data-repo")).toBe("/work/repoB");

    // Delayed repoA response arrives late and must NOT overwrite repoB.
    await act(async () => {
      probeA.resolve({ gitAvailable: true, isRepo: true, repoRoot: "/work/repoA", path: "/work/repoA", error: null });
      await probeA.promise;
    });
    expect(screen.getByTestId("git-sidebar").getAttribute("data-repo")).toBe("/work/repoB");

    // Transition to a non-repo directory hides the Git sidebar cleanly.
    rerender(<GitSidebar active path="/tmp/plain" />);
    await act(async () => {
      probeNonRepo.resolve({ gitAvailable: true, isRepo: false, repoRoot: null, path: "/tmp/plain", error: null });
      await probeNonRepo.promise;
    });

    await waitFor(() => {
      expect(screen.queryByTestId("git-sidebar")).toBeNull();
      expect(screen.queryByTestId("git-sidebar-show")).toBeNull();
    });
  });

  it("discards stale focus re-probe responses for the same path", async () => {
    const first = deferred<GitProbeResult>();
    const second = deferred<GitProbeResult>();
    let call = 0;
    gitMocks.gitProbePath.mockImplementation(() => (++call === 1 ? first.promise : second.promise));

    render(<GitSidebar active path="/work/changing" />);
    fireEvent(window, new Event("focus"));
    expect(gitMocks.gitProbePath).toHaveBeenCalledTimes(2);

    // Newer focus probe finishes first saying it is no longer a repo.
    await act(async () => {
      second.resolve({ gitAvailable: true, isRepo: false, repoRoot: null, path: "/work/changing", error: null });
      await second.promise;
    });
    expect(screen.queryByTestId("git-sidebar-show")).toBeNull();

    // Older in-flight probe completes later saying it was a repo; must be ignored.
    await act(async () => {
      first.resolve({ gitAvailable: true, isRepo: true, repoRoot: "/work/changing", path: "/work/changing", error: null });
      await first.promise;
    });
    expect(screen.queryByTestId("git-sidebar-show")).toBeNull();
  });
});
