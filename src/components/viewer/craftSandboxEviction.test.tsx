import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { trackModuleDocumentDraft } from "../../lib/openFile/closeGuard";
import { useDocumentStore } from "../../stores/documentStore";
import type { FileViewerTabInfo } from "../../types";
import {
  CraftSandboxHost,
  DEFAULT_CRAFT_IDLE_EVICT_MS,
  getMountedCraftSandboxCountForTests,
  isCraftSandboxViewer,
  resetCraftSandboxEvictionForTests,
} from "./craftSandboxEviction";

function officeViewer(path: string, kind: "document" | "pdf" = "document"): FileViewerTabInfo {
  return { path, kind, source: "local" };
}

function Harness({
  items,
  activePath,
}: {
  items: FileViewerTabInfo[];
  activePath: string | null;
}) {
  return (
    <>
      {items.map((viewer) => (
        <CraftSandboxHost key={viewer.path} viewer={viewer} active={viewer.path === activePath}>
          <div data-testid={`pane:${viewer.path}`}>mounted:{viewer.path}</div>
        </CraftSandboxHost>
      ))}
    </>
  );
}

describe("CraftSandboxHost background eviction", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-13T00:00:00Z"));
    useDocumentStore.setState({ documents: {}, moduleDrafts: {} });
    resetCraftSandboxEvictionForTests();
  });

  afterEach(() => {
    cleanup();
    resetCraftSandboxEvictionForTests();
    useDocumentStore.setState({ documents: {}, moduleDrafts: {} });
    vi.useRealTimers();
  });

  it("identifies Craft document viewers and excludes non-Craft providers", () => {
    expect(isCraftSandboxViewer(officeViewer("/docs/a.docx"))).toBe(true);
    expect(isCraftSandboxViewer(officeViewer("/docs/b.xlsx"))).toBe(true);
    expect(isCraftSandboxViewer(officeViewer("/docs/c.pptx"))).toBe(true);
    expect(isCraftSandboxViewer(officeViewer("/docs/d.pdf", "pdf"))).toBe(true);
    expect(isCraftSandboxViewer(officeViewer("/docs/diagram.drawio"))).toBe(false);
    expect(isCraftSandboxViewer({ path: "/docs/a.docx", kind: "document", mode: "source" })).toBe(false);
  });

  it("evicts oldest clean inactive Craft panes beyond the LRU cap and remounts cleanly on re-activation", () => {
    const items = [
      officeViewer("/docs/1.docx"),
      officeViewer("/docs/2.xlsx"),
      officeViewer("/docs/3.pptx"),
      officeViewer("/docs/4.pdf", "pdf"),
    ];

    const view = render(<Harness items={items} activePath="/docs/1.docx" />);
    expect(screen.getByTestId("pane:/docs/1.docx")).toBeTruthy();
    expect(screen.queryByTestId("pane:/docs/2.xlsx")).toBeNull();

    vi.advanceTimersByTime(1_000);
    view.rerender(<Harness items={items} activePath="/docs/2.xlsx" />);
    expect(screen.getByTestId("pane:/docs/1.docx")).toBeTruthy();
    expect(screen.getByTestId("pane:/docs/2.xlsx")).toBeTruthy();

    vi.advanceTimersByTime(1_000);
    view.rerender(<Harness items={items} activePath="/docs/3.pptx" />);
    expect(screen.getByTestId("pane:/docs/1.docx")).toBeTruthy();
    expect(screen.getByTestId("pane:/docs/2.xlsx")).toBeTruthy();
    expect(screen.getByTestId("pane:/docs/3.pptx")).toBeTruthy();

    // Opening a 4th Craft tab makes 3 inactive clean tabs -> oldest (/docs/1.docx) is evicted.
    vi.advanceTimersByTime(1_000);
    view.rerender(<Harness items={items} activePath="/docs/4.pdf" />);
    expect(screen.queryByTestId("pane:/docs/1.docx")).toBeNull();
    expect(screen.getByTestId("pane:/docs/2.xlsx")).toBeTruthy();
    expect(screen.getByTestId("pane:/docs/3.pptx")).toBeTruthy();
    expect(screen.getByTestId("pane:/docs/4.pdf")).toBeTruthy();
    expect(getMountedCraftSandboxCountForTests()).toBe(3);

    // Re-activating the evicted tab immediately remounts it and evicts the next oldest (/docs/2.xlsx).
    vi.advanceTimersByTime(1_000);
    view.rerender(<Harness items={items} activePath="/docs/1.docx" />);
    expect(screen.getByTestId("pane:/docs/1.docx")).toBeTruthy();
    expect(screen.queryByTestId("pane:/docs/2.xlsx")).toBeNull();
    expect(screen.getByTestId("pane:/docs/3.pptx")).toBeTruthy();
    expect(screen.getByTestId("pane:/docs/4.pdf")).toBeTruthy();
  });

  it("evicts clean inactive Craft panes after the idle timeout", () => {
    const items = [officeViewer("/docs/idle.docx"), officeViewer("/docs/idle.pdf", "pdf")];
    const view = render(<Harness items={items} activePath="/docs/idle.docx" />);
    vi.advanceTimersByTime(1_000);
    view.rerender(<Harness items={items} activePath="/docs/idle.pdf" />);

    // Leave both Craft tabs inactive (e.g. user switched to terminal).
    vi.advanceTimersByTime(1_000);
    view.rerender(<Harness items={items} activePath={null} />);
    expect(screen.getByTestId("pane:/docs/idle.docx")).toBeTruthy();
    expect(screen.getByTestId("pane:/docs/idle.pdf")).toBeTruthy();

    // Just before the first tab's idle deadline, both remain mounted.
    act(() => {
      vi.advanceTimersByTime(DEFAULT_CRAFT_IDLE_EVICT_MS - 1_001);
    });
    expect(screen.getByTestId("pane:/docs/idle.docx")).toBeTruthy();
    expect(screen.getByTestId("pane:/docs/idle.pdf")).toBeTruthy();

    // Crossing the first tab's idle deadline evicts only the older tab.
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(screen.queryByTestId("pane:/docs/idle.docx")).toBeNull();
    expect(screen.getByTestId("pane:/docs/idle.pdf")).toBeTruthy();

    // 1 second later, the second tab hits its idle deadline too.
    act(() => {
      vi.advanceTimersByTime(1_000);
    });
    expect(screen.queryByTestId("pane:/docs/idle.pdf")).toBeNull();
    expect(getMountedCraftSandboxCountForTests()).toBe(0);
  });

  it("never evicts a Craft tab that has an active unsaved module draft", () => {
    const dirtyViewer = officeViewer("/docs/dirty.docx");
    const items = [
      dirtyViewer,
      officeViewer("/docs/2.xlsx"),
      officeViewer("/docs/3.pptx"),
      officeViewer("/docs/4.pdf", "pdf"),
    ];

    const view = render(<Harness items={items} activePath="/docs/dirty.docx" />);
    const releaseDraft = trackModuleDocumentDraft({
      path: dirtyViewer.path,
      owner: dirtyViewer,
      saveMode: "original",
      save: async () => true,
      discard: () => undefined,
    });

    vi.advanceTimersByTime(1_000);
    view.rerender(<Harness items={items} activePath="/docs/2.xlsx" />);
    vi.advanceTimersByTime(1_000);
    view.rerender(<Harness items={items} activePath="/docs/3.pptx" />);
    vi.advanceTimersByTime(1_000);
    view.rerender(<Harness items={items} activePath="/docs/4.pdf" />);

    // Even beyond the idle timeout, the dirty Craft pane stays mounted.
    act(() => {
      vi.advanceTimersByTime(DEFAULT_CRAFT_IDLE_EVICT_MS + 60_000);
    });
    expect(screen.getByTestId("pane:/docs/dirty.docx")).toBeTruthy();
    expect(screen.queryByTestId("pane:/docs/2.xlsx")).toBeNull();
    expect(screen.queryByTestId("pane:/docs/3.pptx")).toBeNull();

    // Once the draft is cleared while still idle beyond the timeout, it is eligible for eviction.
    act(() => {
      releaseDraft();
    });
    expect(screen.queryByTestId("pane:/docs/dirty.docx")).toBeNull();
  });

  it("does not evict non-Craft document providers", () => {
    const items = [
      officeViewer("/docs/arch.drawio"),
      officeViewer("/docs/1.docx"),
      officeViewer("/docs/2.xlsx"),
      officeViewer("/docs/3.pptx"),
    ];
    const view = render(<Harness items={items} activePath="/docs/arch.drawio" />);
    for (const next of ["/docs/1.docx", "/docs/2.xlsx", "/docs/3.pptx"]) {
      vi.advanceTimersByTime(1_000);
      view.rerender(<Harness items={items} activePath={next} />);
    }
    act(() => {
      vi.advanceTimersByTime(DEFAULT_CRAFT_IDLE_EVICT_MS + 60_000);
    });
    expect(screen.getByTestId("pane:/docs/arch.drawio")).toBeTruthy();
  });
});
