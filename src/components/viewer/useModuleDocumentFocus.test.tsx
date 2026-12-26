import { act, cleanup, render } from "@testing-library/react";
import { useRef } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useModuleDocumentFocus } from "./useModuleDocumentFocus";

function CraftHarness({ active, phase, blocked = false }: { active: boolean; phase: string; blocked?: boolean }) {
  const rootRef = useRef<HTMLElement>(null);
  useModuleDocumentFocus({
    active,
    blocked,
    rootRef,
    slug: "taoffice-word",
    readyKey: "doc-1",
  });
  return (
    <section ref={rootRef} data-testid="file-viewer">
      <section data-testid="taoffice-craft" data-phase={phase}>
        <iframe data-testid="craft-frame" title="WordCraft" />
      </section>
    </section>
  );
}

function PdfHarness({ active, opening, locked = false, pdfSurface }: {
  active: boolean; opening: boolean; locked?: boolean; pdfSurface: HTMLElement;
}) {
  const rootRef = useRef<HTMLElement>(null);
  useModuleDocumentFocus({
    active,
    blocked: false,
    rootRef,
    pdfSurface,
    slug: "taoffice-pdf",
    readyKey: "pdf-1",
  });
  return (
    <section ref={rootRef} data-testid="file-viewer">
      <div className="pdf-workspace-document">
        {opening && <span role="status">Opening…</span>}
        {locked && <button type="button" data-testid="taoffice-pdf-password-open">Enter password…</button>}
      </div>
    </section>
  );
}

afterEach(() => {
  cleanup();
  document.body.replaceChildren();
  vi.useRealTimers();
});

describe("useModuleDocumentFocus", () => {
  it("focuses the TaOffice editor frame when a newly opened Craft document transitions to ready", async () => {
    vi.useFakeTimers();
    const tablist = document.createElement("div");
    tablist.setAttribute("role", "tablist");
    const tab = document.createElement("div");
    tab.setAttribute("role", "tab");
    tab.tabIndex = 0;
    tablist.append(tab);
    document.body.append(tablist);
    tab.focus();

    const view = render(<CraftHarness active phase="opening" />);
    const frame = view.getByTestId("craft-frame");
    expect(document.activeElement).toBe(tab);

    view.rerender(<CraftHarness active phase="ready" />);
    await act(async () => {
      await Promise.resolve();
      vi.advanceTimersToNextFrame();
    });
    expect(document.activeElement).toBe(frame);
  });

  it("preserves keyboard tab navigation and user-focused inputs instead of stealing focus", async () => {
    vi.useFakeTimers();
    const tablist = document.createElement("div");
    tablist.setAttribute("role", "tablist");
    tablist.dataset.keyboardNavigation = "true";
    const tab = document.createElement("div");
    tab.setAttribute("role", "tab");
    tab.tabIndex = 0;
    tablist.append(tab);
    document.body.append(tablist);
    tab.focus();

    const view = render(<CraftHarness active phase="ready" />);
    act(() => { vi.advanceTimersToNextFrame(); });
    expect(document.activeElement).toBe(tab);

    delete tablist.dataset.keyboardNavigation;
    const input = document.createElement("input");
    document.body.append(input);
    view.rerender(<CraftHarness active={false} phase="ready" />);
    view.rerender(<CraftHarness active phase="ready" />);
    input.focus();
    act(() => { vi.advanceTimersToNextFrame(); });
    expect(document.activeElement).toBe(input);
  });

  it("focuses the active PDF surface iframe once opening finishes, but skips locked PDFs", async () => {
    vi.useFakeTimers();
    const surface = document.createElement("div");
    const section = document.createElement("section");
    const frame = document.createElement("iframe");
    section.append(frame);
    surface.append(section);
    document.body.append(surface);

    const view = render(<PdfHarness active opening pdfSurface={surface} />);
    act(() => { vi.advanceTimersToNextFrame(); });
    expect(document.activeElement).not.toBe(frame);

    view.rerender(<PdfHarness active opening={false} locked pdfSurface={surface} />);
    await act(async () => {
      await Promise.resolve();
      vi.advanceTimersToNextFrame();
    });
    expect(document.activeElement).not.toBe(frame);

    view.rerender(<PdfHarness active opening={false} locked={false} pdfSurface={surface} />);
    await act(async () => {
      await Promise.resolve();
      vi.advanceTimersToNextFrame();
    });
    expect(document.activeElement).toBe(frame);
  });
});
