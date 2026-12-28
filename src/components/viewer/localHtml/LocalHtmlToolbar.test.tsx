import { useState } from "react";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { LocalHtmlDevice } from "../../../lib/openFile/localHtmlTransferState";
import { LocalHtmlToolbar } from "./LocalHtmlToolbar";

function Toolbar({ change = vi.fn() }: { change?: (value: string) => void }) {
  const [device, setDevice] = useState<LocalHtmlDevice>("desktop");
  const [split, setSplit] = useState(false);
  return <LocalHtmlToolbar
    path="/report.html"
    address="file:///report.html"
    source="workspace"
    canBack={false}
    canForward={false}
    loading={false}
    busy={false}
    device={device}
    zoom={100}
    split={split}
    showConsole={false}
    entryRoute=""
    isEntryRoute
    onBack={vi.fn()}
    onForward={vi.fn()}
    onReload={vi.fn()}
    onReturnEntry={vi.fn()}
    onDevice={(value) => { change(value); setDevice(value); }}
    onZoom={vi.fn()}
    onSplit={setSplit}
    onToggleConsole={vi.fn()}
    onSystemOpen={vi.fn()}
    onWorkspaceOpen={vi.fn()}
  />;
}

afterEach(cleanup);

describe("Local HTML toolbar", () => {
  it("uses two named groups with one selected keyboard stop apiece", () => {
    render(<Toolbar />);
    const groups = screen.getAllByRole("radiogroup");
    expect(groups).toHaveLength(2);
    for (const group of groups) {
      expect(group).toHaveAccessibleName();
      const selected = within(group).getByRole("radio", { checked: true });
      expect(selected).toHaveAttribute("tabindex", "0");
      for (const option of within(group).getAllByRole("radio", { checked: false })) {
        expect(option).toHaveAttribute("tabindex", "-1");
      }
    }
  });

  it("moves selection and focus together without changing the other group", async () => {
    const user = userEvent.setup();
    const change = vi.fn();
    render(<Toolbar change={change} />);
    const desktop = screen.getByTestId("html-device-desktop");
    const tablet = screen.getByTestId("html-device-tablet");
    const mobile = screen.getByTestId("html-device-mobile");
    desktop.focus();
    await user.keyboard("{ArrowLeft}");
    expect(mobile).toHaveFocus();
    expect(mobile).toHaveAttribute("aria-checked", "true");
    await user.keyboard("{ArrowRight}{ArrowDown}");
    expect(tablet).toHaveFocus();
    await user.keyboard("{End}{Home}");
    expect(desktop).toHaveFocus();
    expect(change.mock.calls.flat()).toEqual(["mobile", "desktop", "tablet", "mobile", "desktop"]);
    await user.tab();
    expect(screen.getByTestId("html-zoom")).toHaveFocus();
    await user.tab();
    expect(screen.getByTestId("html-mode-preview")).toHaveFocus();
    await user.keyboard("{ArrowRight}");
    expect(screen.getByTestId("html-mode-split")).toHaveFocus();
    expect(screen.getByTestId("html-mode-split")).toHaveAttribute("aria-checked", "true");
    expect(desktop).toHaveAttribute("aria-checked", "true");
    await user.keyboard("{ArrowUp}");
    expect(screen.getByTestId("html-mode-preview")).toHaveFocus();
  });

  it("leaves composition and modified shortcuts alone and scopes navigation to one viewer", () => {
    const change = vi.fn();
    render(<><Toolbar change={change} /><Toolbar /></>);
    const [first, second] = screen.getAllByTestId("html-device-desktop");
    first.focus();
    for (const modifier of ["isComposing", "ctrlKey", "altKey", "metaKey", "shiftKey"]) {
      expect(fireEvent.keyDown(first, { key: "ArrowRight", [modifier]: true })).toBe(true);
    }
    expect(change).not.toHaveBeenCalled();
    expect(first).toHaveFocus();
    expect(fireEvent.keyDown(first, { key: "ArrowRight" })).toBe(false);
    expect(change).toHaveBeenCalledExactlyOnceWith("tablet");
    expect(second).toHaveAttribute("aria-checked", "true");
    expect(screen.getAllByTestId("html-device-tablet")[0]).toHaveFocus();
  });
});
