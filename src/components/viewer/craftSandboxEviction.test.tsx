import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { trackModuleDocumentDraft } from "../../lib/openFile/closeGuard";
import { useDocumentStore } from "../../stores/documentStore";
import type { FileViewerTabInfo } from "../../types";
import {
  CraftSandboxHost,
  DEFAULT_CRAFT_IDLE_EVICT_MS,
  configureCraftSandboxEvictionForTests,
  getMountedCraftSandboxCountForTests,
  isCraftSandboxViewer,
  resetCraftSandboxEvictionForTests,
} from "./craftSandboxEviction";
import {
  isDraftVersionDismissed,
  markDraftVersionDismissed,
  moduleDocumentSessionKey,
  resetModuleDocumentEditOwnersForTests,
  setDocumentBusyOperation,
  setDocumentUnlockedState,
  useModuleDocumentEditOwner,
} from "./useModuleDocumentEditOwner";

function officeViewer(path: string, kind: "document" | "pdf" = "document"): FileViewerTabInfo {
  return { path, kind, source: "local" };
}

async function flushCoalescedEviction() {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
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

describe("CraftSandboxHost background eviction and edit ownership", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-13T00:00:00Z"));
    useDocumentStore.setState({ documents: {}, moduleDrafts: {} });
    resetCraftSandboxEvictionForTests();
    resetModuleDocumentEditOwnersForTests();
  });

  afterEach(() => {
    cleanup();
    resetCraftSandboxEvictionForTests();
    resetModuleDocumentEditOwnersForTests();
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

  it("evicts oldest clean inactive Craft panes beyond the LRU cap and remounts cleanly on re-activation", async () => {
    const items = [
      officeViewer("/docs/1.docx"),
      officeViewer("/docs/2.xlsx"),
      officeViewer("/docs/3.pptx"),
      officeViewer("/docs/4.pdf", "pdf"),
    ];

    const view = render(<Harness items={items} activePath="/docs/1.docx" />);
    await flushCoalescedEviction();
    expect(screen.getByTestId("pane:/docs/1.docx")).toBeTruthy();
    expect(screen.queryByTestId("pane:/docs/2.xlsx")).toBeNull();

    vi.advanceTimersByTime(1_000);
    view.rerender(<Harness items={items} activePath="/docs/2.xlsx" />);
    await flushCoalescedEviction();
    expect(screen.getByTestId("pane:/docs/1.docx")).toBeTruthy();
    expect(screen.getByTestId("pane:/docs/2.xlsx")).toBeTruthy();

    vi.advanceTimersByTime(1_000);
    view.rerender(<Harness items={items} activePath="/docs/3.pptx" />);
    await flushCoalescedEviction();
    expect(screen.getByTestId("pane:/docs/1.docx")).toBeTruthy();
    expect(screen.getByTestId("pane:/docs/2.xlsx")).toBeTruthy();
    expect(screen.getByTestId("pane:/docs/3.pptx")).toBeTruthy();

    // Opening a 4th Craft tab makes 3 inactive clean tabs -> oldest (/docs/1.docx) is evicted.
    vi.advanceTimersByTime(1_000);
    view.rerender(<Harness items={items} activePath="/docs/4.pdf" />);
    await flushCoalescedEviction();
    expect(screen.queryByTestId("pane:/docs/1.docx")).toBeNull();
    expect(screen.getByTestId("pane:/docs/2.xlsx")).toBeTruthy();
    expect(screen.getByTestId("pane:/docs/3.pptx")).toBeTruthy();
    expect(screen.getByTestId("pane:/docs/4.pdf")).toBeTruthy();
    expect(getMountedCraftSandboxCountForTests()).toBe(3);

    // Re-activating the evicted tab immediately remounts it and evicts the next oldest (/docs/2.xlsx).
    vi.advanceTimersByTime(1_000);
    view.rerender(<Harness items={items} activePath="/docs/1.docx" />);
    await flushCoalescedEviction();
    expect(screen.getByTestId("pane:/docs/1.docx")).toBeTruthy();
    expect(screen.queryByTestId("pane:/docs/2.xlsx")).toBeNull();
    expect(screen.getByTestId("pane:/docs/3.pptx")).toBeTruthy();
    expect(screen.getByTestId("pane:/docs/4.pdf")).toBeTruthy();
  });

  it("does not evict or remount the newly activated oldest tab when maxBackground is 0", async () => {
    configureCraftSandboxEvictionForTests({ maxBackground: 0 });
    const mountCounts = { a: 0, b: 0 };
    function Counter({ id }: { id: "a" | "b" }) {
      vi.fn(() => { mountCounts[id] += 1; })();
      return <div data-testid={`pane:${id}`}>{id}</div>;
    }
    const items = [officeViewer("/docs/first.docx"), officeViewer("/docs/second.xlsx")];
    const view = render(
      <>
        <CraftSandboxHost viewer={items[0]} active><Counter id="a" /></CraftSandboxHost>
        <CraftSandboxHost viewer={items[1]} active={false}><Counter id="b" /></CraftSandboxHost>
      </>,
    );
    await flushCoalescedEviction();
    expect(screen.getByTestId("pane:a")).toBeTruthy();

    // Activate tab b while keeping maxBackground = 0 -> coalesced microtask evicts a and keeps b mounted without remount!
    view.rerender(
      <>
        <CraftSandboxHost viewer={items[0]} active={false}><Counter id="a" /></CraftSandboxHost>
        <CraftSandboxHost viewer={items[1]} active><Counter id="b" /></CraftSandboxHost>
      </>,
    );
    await flushCoalescedEviction();
    expect(screen.queryByTestId("pane:a")).toBeNull();
    expect(screen.getByTestId("pane:b")).toBeTruthy();
    expect(mountCounts.b).toBe(1);
  });

  it("evicts clean inactive Craft panes after the idle timeout", async () => {
    const items = [officeViewer("/docs/idle.docx"), officeViewer("/docs/idle.pdf", "pdf")];
    const view = render(<Harness items={items} activePath="/docs/idle.docx" />);
    await flushCoalescedEviction();
    vi.advanceTimersByTime(1_000);
    view.rerender(<Harness items={items} activePath="/docs/idle.pdf" />);
    await flushCoalescedEviction();

    // Leave both Craft tabs inactive (e.g. user switched to terminal).
    vi.advanceTimersByTime(1_000);
    view.rerender(<Harness items={items} activePath={null} />);
    await flushCoalescedEviction();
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

  it("protects dirty drafts, active save/export, unlocked state, and duplicate-tab owners from background eviction", async () => {
    configureCraftSandboxEvictionForTests({ maxBackground: 0 });
    const pdf = officeViewer("/docs/secret.pdf", "pdf");
    const other = officeViewer("/docs/other.docx");
    const sessionKey = moduleDocumentSessionKey(pdf.path, "taoffice-pdf");

    const view = render(<Harness items={[pdf, other]} activePath={pdf.path} />);
    await flushCoalescedEviction();

    // Mark busy export + unlocked state -> moving to background allows temporary overshoot above cap 0.
    setDocumentBusyOperation(sessionKey, "export-1", true);
    setDocumentUnlockedState(sessionKey, true);
    view.rerender(<Harness items={[pdf, other]} activePath={other.path} />);
    await flushCoalescedEviction();
    expect(screen.getByTestId(`pane:${pdf.path}`)).toBeTruthy();

    // Clearing busy export still keeps unlocked PDF protected.
    setDocumentBusyOperation(sessionKey, "export-1", false);
    await flushCoalescedEviction();
    expect(screen.getByTestId(`pane:${pdf.path}`)).toBeTruthy();

    // Clearing unlocked protection allows immediate eviction on next reconcile.
    setDocumentUnlockedState(sessionKey, false);
    await flushCoalescedEviction();
    expect(screen.queryByTestId(`pane:${pdf.path}`)).toBeNull();

    // Dirty draft protection also holds until released.
    view.rerender(<Harness items={[pdf, other]} activePath={pdf.path} />);
    await flushCoalescedEviction();
    const releaseDraft = trackModuleDocumentDraft({
      path: pdf.path,
      owner: pdf,
      saveMode: "original",
      save: async () => true,
      discard: () => undefined,
    });
    view.rerender(<Harness items={[pdf, other]} activePath={other.path} />);
    await flushCoalescedEviction();
    expect(screen.getByTestId(`pane:${pdf.path}`)).toBeTruthy();
    releaseDraft();
    await flushCoalescedEviction();
    expect(screen.queryByTestId(`pane:${pdf.path}`)).toBeNull();
  });

  it("keeps edit ownership on the primary host across duplicate tabs and hands off only when primary closes", async () => {
    configureCraftSandboxEvictionForTests({ maxBackground: 0 });
    const shared = officeViewer("/docs/shared.docx");
    const other = officeViewer("/docs/other.xlsx");
    function OwnerProbe({ tag }: { tag: string }) {
      const owns = useModuleDocumentEditOwner(shared.path, "taoffice-word", true);
      return <div data-testid={`owner:${tag}`}>{String(owns)}</div>;
    }

    const view = render(
      <>
        <CraftSandboxHost key="tab-1" viewer={shared} active><OwnerProbe tag="tab-1" /></CraftSandboxHost>
        <CraftSandboxHost key="tab-2" viewer={shared} active={false}><OwnerProbe tag="tab-2" /></CraftSandboxHost>
        <CraftSandboxHost key="tab-3" viewer={other} active={false}><div data-testid="pane:other" /></CraftSandboxHost>
      </>,
    );
    await flushCoalescedEviction();
    expect(screen.getByTestId("owner:tab-1")).toHaveTextContent("true");

    // Switching to tab-2 keeps tab-1 as primary edit owner and protects tab-1 from eviction.
    view.rerender(
      <>
        <CraftSandboxHost key="tab-1" viewer={shared} active={false}><OwnerProbe tag="tab-1" /></CraftSandboxHost>
        <CraftSandboxHost key="tab-2" viewer={shared} active><OwnerProbe tag="tab-2" /></CraftSandboxHost>
        <CraftSandboxHost key="tab-3" viewer={other} active={false}><div data-testid="pane:other" /></CraftSandboxHost>
      </>,
    );
    await flushCoalescedEviction();
    expect(screen.getByTestId("owner:tab-1")).toHaveTextContent("true");
    expect(screen.getByTestId("owner:tab-2")).toHaveTextContent("false");

    // Closing tab-1 (unmounting its CraftSandboxHost) cleanly transfers ownership to tab-2.
    view.rerender(
      <>
        <CraftSandboxHost key="tab-2" viewer={shared} active><OwnerProbe tag="tab-2" /></CraftSandboxHost>
        <CraftSandboxHost key="tab-3" viewer={other} active={false}><div data-testid="pane:other" /></CraftSandboxHost>
      </>,
    );
    await flushCoalescedEviction();
    expect(screen.getByTestId("owner:tab-2")).toHaveTextContent("true");
  });

  it("tracks dismissed draft versions per document session without suppressing newer versions", () => {
    const key = moduleDocumentSessionKey("/docs/memo.docx", "taoffice-word");
    markDraftVersionDismissed(key, "draft-1:100");
    expect(isDraftVersionDismissed(key, "draft-1:100")).toBe(true);
    expect(isDraftVersionDismissed(key, "draft-2:200")).toBe(false);
  });

  it("does not evict non-Craft document providers", async () => {
    const items = [
      officeViewer("/docs/arch.drawio"),
      officeViewer("/docs/1.docx"),
      officeViewer("/docs/2.xlsx"),
      officeViewer("/docs/3.pptx"),
    ];
    const view = render(<Harness items={items} activePath="/docs/arch.drawio" />);
    await flushCoalescedEviction();
    for (const next of ["/docs/1.docx", "/docs/2.xlsx", "/docs/3.pptx"]) {
      vi.advanceTimersByTime(1_000);
      view.rerender(<Harness items={items} activePath={next} />);
      await flushCoalescedEviction();
    }
    act(() => {
      vi.advanceTimersByTime(DEFAULT_CRAFT_IDLE_EVICT_MS + 60_000);
    });
    expect(screen.getByTestId("pane:/docs/arch.drawio")).toBeTruthy();
  });
});
