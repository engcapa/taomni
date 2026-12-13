import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { resetNotepadPreferences, useNotepadPreferences } from "../../stores/notepadPreferences";
import { NotepadJsonBar } from "./NotepadJsonBar";

beforeEach(() => {
  localStorage.clear();
  resetNotepadPreferences();
});

afterEach(cleanup);

describe("NotepadJsonBar (TASK-10 / TASK-05)", () => {
  it("reports valid JSON, triggers revision-bound formatting, and exposes Code Editor switch", () => {
    const onFormatJson = vi.fn();
    const onSwitchToCode = vi.fn();

    render(
      <NotepadJsonBar
        path="/atlas/package.json"
        content='{"name":"atlas"}'
        revision={4}
        readOnly={false}
        onFormatJson={onFormatJson}
        onJumpDiagnostic={vi.fn()}
        onSwitchToCode={onSwitchToCode}
      />,
    );

    expect(screen.getByTestId("notepad-json-status").getAttribute("data-valid")).toBe("true");
    fireEvent.click(screen.getByTestId("notepad-json-format"));
    expect(onFormatJson).toHaveBeenCalledWith(4);

    fireEvent.click(screen.getByTestId("notepad-open-code-editor"));
    expect(onSwitchToCode).toHaveBeenCalledTimes(1);
  });

  it("persists turning the check off across reopen while editing and Code Editor handoff stay available", () => {
    const props = {
      path: "/atlas/package.json",
      content: '{"name":"atlas"}',
      revision: 1,
      readOnly: false,
      onFormatJson: vi.fn(),
      onJumpDiagnostic: vi.fn(),
      onSwitchToCode: vi.fn(),
    };
    const { unmount } = render(<NotepadJsonBar {...props} />);
    fireEvent.click(screen.getByTestId("notepad-json-toggle"));
    expect(screen.queryByTestId("notepad-json-status")).toBeNull();
    expect(useNotepadPreferences.getState().jsonCheck).toBe(false);
    expect(JSON.parse(localStorage.getItem("taomni.notepad.preferences.v1") ?? "{}").jsonCheck).toBe(false);
    unmount();

    render(<NotepadJsonBar {...props} />);
    expect(screen.getByTestId("notepad-json-toggle").getAttribute("aria-pressed")).toBe("false");
    expect(screen.queryByTestId("notepad-json-status")).toBeNull();
    expect(screen.getByTestId("notepad-json-format")).not.toBeDisabled();
    expect(screen.getByTestId("notepad-open-code-editor")).not.toBeDisabled();
  });

  it("displays clickable syntax diagnostic for invalid JSON and jumps to its offset", () => {
    const onJumpDiagnostic = vi.fn();
    render(
      <NotepadJsonBar
        path="/atlas/package.json"
        content={'{\n  "name": "atlas"\n  "broken": true\n}'}
        revision={2}
        readOnly={false}
        onFormatJson={vi.fn()}
        onJumpDiagnostic={onJumpDiagnostic}
      />,
    );

    fireEvent.click(screen.getByTestId("notepad-json-diagnostic"));
    expect(onJumpDiagnostic).toHaveBeenCalledWith(expect.objectContaining({
      line: expect.any(Number),
      column: expect.any(Number),
      offset: expect.any(Number),
    }));
  });

  it("disables the Code Editor switch with a visible reason when switching is not allowed", () => {
    const onSwitchToCode = vi.fn();
    render(
      <NotepadJsonBar
        path="/atlas/package.json"
        content='{"name":"atlas"}'
        revision={1}
        readOnly
        onFormatJson={vi.fn()}
        onJumpDiagnostic={vi.fn()}
        onSwitchToCode={onSwitchToCode}
        switchToCodeDisabledReason="Read-only document cannot switch editors"
      />,
    );
    const button = screen.getByTestId("notepad-open-code-editor");
    expect(button).toBeDisabled();
    expect(screen.getByTestId("notepad-open-code-editor-reason").textContent).toContain("Read-only");
    expect(screen.getByTestId("notepad-json-format")).toBeDisabled();
    fireEvent.click(button);
    expect(onSwitchToCode).not.toHaveBeenCalled();
  });
});
