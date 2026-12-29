import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it } from "vitest";
import { registerShellKeyClaim } from "../../lib/shellKeyClaims";
import { useTabOverviewStore } from "../../stores/tabOverviewStore";
import { useAppStore } from "../../stores/appStore";
import { usePlatformShortcuts } from "./usePlatformShortcuts";

function Surface() {
  usePlatformShortcuts();
  return <div data-testid="editor"><input aria-label="Editor" /></div>;
}

beforeEach(() => {
  useAppStore.setState({ activeSideTab: "workspaces" });
  useTabOverviewStore.setState({ open: false });
});
afterEach(cleanup);

it("yields Recent Locations to the focused editor and keeps overview available outside it", () => {
  const { getByTestId, getByLabelText } = render(<Surface />);
  const release = registerShellKeyClaim(getByTestId("editor"), (event) =>
    event.ctrlKey && event.shiftKey && event.key.toLowerCase() === "e");
  try {
    fireEvent.keyDown(getByLabelText("Editor"), { ctrlKey: true, shiftKey: true, key: "E" });
    expect(useTabOverviewStore.getState().open).toBe(false);
    fireEvent.keyDown(document.body, { ctrlKey: true, shiftKey: true, key: "E" });
    expect(useTabOverviewStore.getState().open).toBe(true);
  } finally {
    release();
  }
});

it("opens once per press when an IME forwards the first keydown as a repeat", () => {
  render(<Surface />);
  const chord = { ctrlKey: true, shiftKey: true, key: "E", code: "KeyE", repeat: true };
  fireEvent.keyDown(document.body, chord);
  expect(useTabOverviewStore.getState().open).toBe(true);
  fireEvent.keyDown(document.body, chord);
  expect(useTabOverviewStore.getState().open).toBe(true);
  fireEvent.keyUp(document.body, { key: "E", code: "KeyE" });
  fireEvent.keyDown(document.body, chord);
  expect(useTabOverviewStore.getState().open).toBe(false);
});

it("does not toggle twice for duplicate keydowns and releases its press on window blur", () => {
  const { getByLabelText } = render(<Surface />);
  const chord = { ctrlKey: true, shiftKey: true, key: "E", code: "KeyE" };
  fireEvent.keyDown(document.body, chord);
  expect(useTabOverviewStore.getState().open).toBe(true);
  fireEvent.keyDown(getByLabelText("Editor"), chord);
  expect(useTabOverviewStore.getState().open).toBe(true);
  fireEvent.blur(window);
  fireEvent.keyDown(document.body, { ...chord, repeat: true });
  expect(useTabOverviewStore.getState().open).toBe(false);
});

it("keeps the rail-only Explorer surface collapsed on Ctrl+B and restores the toggle afterwards", () => {
  render(<Surface />);
  act(() => useAppStore.setState({ activeSideTab: "explorer", sidebarCollapsed: true }));

  fireEvent.keyDown(document.body, { ctrlKey: true, key: "b", code: "KeyB" });
  expect(useAppStore.getState().sidebarCollapsed).toBe(true);

  // Returning to a mode with real sidebar content restores the shortcut.
  act(() => useAppStore.getState().setActiveSideTab("sessions"));
  expect(useAppStore.getState().sidebarCollapsed).toBe(false);
  fireEvent.keyDown(document.body, { ctrlKey: true, key: "b", code: "KeyB" });
  expect(useAppStore.getState().sidebarCollapsed).toBe(true);
});

it("keeps HTML rail-only on Ctrl+B and restores the toggle afterwards", () => {
  render(<Surface />);
  act(() => useAppStore.setState({ activeSideTab: "html-preview", sidebarCollapsed: true, sessionsSidebarCollapsed: false }));

  fireEvent.keyDown(document.body, { ctrlKey: true, key: "b", code: "KeyB" });
  expect(useAppStore.getState().sidebarCollapsed).toBe(true);
  expect(useAppStore.getState().sessionsSidebarCollapsed).toBe(false);

  act(() => useAppStore.getState().setActiveSideTab("sessions"));
  expect(useAppStore.getState().sidebarCollapsed).toBe(false);
  fireEvent.keyDown(document.body, { ctrlKey: true, key: "b", code: "KeyB" });
  expect(useAppStore.getState().sidebarCollapsed).toBe(true);
});

it("yields Ctrl+B inside an editable grid so worksheet formatting shortcuts handle it", () => {
  const { container } = render(<>
    <Surface />
    <div role="grid" aria-readonly="false"><button type="button" data-testid="grid-cell">Cell</button></div>
  </>);
  act(() => useAppStore.setState({ activeSideTab: "sessions", sidebarCollapsed: false }));
  const cell = container.querySelector('[data-testid="grid-cell"]')!;
  fireEvent.keyDown(cell, { ctrlKey: true, key: "b", code: "KeyB" });
  expect(useAppStore.getState().sidebarCollapsed).toBe(false);
  fireEvent.keyDown(document.body, { ctrlKey: true, key: "b", code: "KeyB" });
  expect(useAppStore.getState().sidebarCollapsed).toBe(true);
});
