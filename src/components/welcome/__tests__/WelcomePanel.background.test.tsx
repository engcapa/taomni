import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ipcMocks, workspace } from "../../tests/welcomePanel/harness";
import { useVisibleRecentWorkspaces } from "../useVisibleRecentWorkspaces";
import { WelcomePanel } from "../../WelcomePanel";
import { useAppStore } from "../../../stores/appStore";

const renderLaunchCards = vi.hoisted(() => vi.fn());
vi.mock("../PlatformLaunchCards", () => ({ PlatformLaunchCards: () => {
  renderLaunchCards();
  return <div>Home launch cards</div>;
} }));

beforeEach(() => {
  ipcMocks.listLocalShells.mockResolvedValue([]);
  ipcMocks.listCommonLocalDirectories.mockResolvedValue([]);
  ipcMocks.listWslDistros.mockResolvedValue([]);
  ipcMocks.listenWelcomeDirectoriesChanged.mockResolvedValue(() => undefined);
  useAppStore.setState({ recentWorkspaces: [workspace("a", "Alpha", "/alpha", 1, "folder")] });
});
afterEach(() => { cleanup(); vi.clearAllMocks(); });

it("preserves Home filters while hidden and refreshes current history and handlers when shown", async () => {
  const open = vi.fn();
  const nextOpen = vi.fn();
  const props = { onStartLocalTerminal: vi.fn(), onNewSession: vi.fn(), onOpenRecentWorkspace: open };
  const { rerender } = render(<WelcomePanel {...props} active />);
  await waitFor(() => expect(ipcMocks.listLocalShells).toHaveBeenCalled());
  const workspaceTab = screen.getByTestId("welcome-history-tab-workspaces");
  fireEvent.click(workspaceTab);
  const query = screen.getByTestId("welcome-recent-workspace-filter");
  fireEvent.change(query, { target: { value: "Alpha" } });
  rerender(<WelcomePanel {...props} active={false} />);
  const rendersWhileHidden = renderLaunchCards.mock.calls.length;
  act(() => useAppStore.setState({ recentWorkspaces: [workspace("b", "Beta", "/beta", 2, "folder")] }));
  rerender(<WelcomePanel {...props} onOpenRecentWorkspace={nextOpen} active={false} />);
  expect(renderLaunchCards).toHaveBeenCalledTimes(rendersWhileHidden);
  expect(query).toHaveValue("Alpha");
  rerender(<WelcomePanel {...props} onOpenRecentWorkspace={nextOpen} active />);
  expect(screen.getByTestId("welcome-recent-workspace-filter")).toHaveValue("Alpha");
  fireEvent.change(screen.getByTestId("welcome-recent-workspace-filter"), { target: { value: "Beta" } });
  fireEvent.click(screen.getByText("Beta"));
  expect(nextOpen).toHaveBeenCalledWith(expect.objectContaining({ id: "b" }));
  expect(open).not.toHaveBeenCalled();
});

it("does not rerender the background router and reads the current list on return", () => {
  const renders = vi.fn();
  const provided = [workspace("override", "Other", "/other", 4, "folder")];
  const { result, rerender } = renderHook(({ active, override }) => {
    renders();
    return useVisibleRecentWorkspaces(active, override ? provided : undefined);
  }, { initialProps: { active: true, override: false } });
  const original = result.current;
  rerender({ active: false, override: false });
  renders.mockClear();
  const latest = [workspace("b", "Beta", "/beta", 2, "folder")];
  act(() => useAppStore.setState({ recentWorkspaces: latest }));
  expect(renders).not.toHaveBeenCalled();
  expect(result.current).toBe(original);
  rerender({ active: true, override: false });
  expect(result.current).toBe(latest);
  rerender({ active: true, override: true });
  act(() => useAppStore.getState().clearRecentWorkspaces());
  expect(result.current).toBe(provided);
  rerender({ active: true, override: false });
  expect(result.current).toEqual([]);
});
