import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { NotepadJsonBar } from "./NotepadJsonBar";

afterEach(cleanup);

describe("NotepadJsonBar (TASK-10 / TASK-05)", () => {
  it("reports valid JSON, triggers revision-bound formatting, toggles diagnostics off, and exposes Code Editor switch", () => {
    const onFormatJson = vi.fn();
    const onJumpDiagnostic = vi.fn();
    const onSwitchToCode = vi.fn();

    render(
      <NotepadJsonBar
        path="/atlas/package.json"
        content='{"name":"atlas"}'
        revision={4}
        readOnly={false}
        onFormatJson={onFormatJson}
        onJumpDiagnostic={onJumpDiagnostic}
        onSwitchToCode={onSwitchToCode}
      />,
    );

    expect(screen.getByTestId("notepad-json-status").getAttribute("data-valid")).toBe("true");
    fireEvent.click(screen.getByTestId("notepad-json-format"));
    expect(onFormatJson).toHaveBeenCalledWith(4);

    fireEvent.click(screen.getByTestId("notepad-open-code-editor"));
    expect(onSwitchToCode).toHaveBeenCalledTimes(1);

    // Turning diagnostics off degrades cleanly without removing editing or Code Editor handoff.
    fireEvent.click(screen.getByTestId("notepad-json-toggle"));
    expect(screen.queryByTestId("notepad-json-status")).toBeNull();
    expect(screen.getByTestId("notepad-open-code-editor")).toBeTruthy();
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

    const diagBtn = screen.getByTestId("notepad-json-diagnostic");
    fireEvent.click(diagBtn);
    expect(onJumpDiagnostic).toHaveBeenCalledWith(expect.objectContaining({
      line: expect.any(Number),
      column: expect.any(Number),
      offset: expect.any(Number),
    }));
  });
});
