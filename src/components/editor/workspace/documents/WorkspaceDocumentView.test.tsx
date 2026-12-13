import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { selectCodeWorkspaceUi, useCodeWorkspaceStore, type WorkspaceGroupEntry } from "../../../../stores/codeWorkspaceStore";
import { WorkspaceDocumentView } from "./WorkspaceDocumentView";

const viewerSpy = vi.hoisted(() => ({
  calls: [] as Array<{ path: string; pdfSurface: HTMLDivElement | null | undefined; embeddedInWorkspace?: boolean; onLocateOriginalView?: () => void }>,
}));

vi.mock("../../../viewer/ViewerShell", () => ({
  ViewerContent: (props: {
    viewer: { path: string };
    pdfSurface?: HTMLDivElement | null;
    embeddedInWorkspace?: boolean;
    onLocateOriginalView?: () => void;
  }) => {
    viewerSpy.calls.push({
      path: props.viewer.path,
      pdfSurface: props.pdfSurface,
      embeddedInWorkspace: props.embeddedInWorkspace,
      onLocateOriginalView: props.onLocateOriginalView,
    });
    return (
      <div data-testid="mock-viewer-content" data-path={props.viewer.path} data-has-pdf-surface={Boolean(props.pdfSurface)}>
        {props.onLocateOriginalView && (
          <button type="button" data-testid="trigger-locate-original" onClick={props.onLocateOriginalView}>locate</button>
        )}
      </div>
    );
  },
}));

vi.mock("../../../../lib/sftp", () => ({
  parentPath: (p: string) => p.split("/").slice(0, -1).join("/") || "/",
  sftpOpenPath: vi.fn(async () => {}),
}));

vi.mock("../../../../lib/explorer/openExplorer", () => ({
  openExplorer: vi.fn(async () => {}),
}));

beforeEach(() => {
  viewerSpy.calls.length = 0;
  useCodeWorkspaceStore.getState().disposeInstance("ws-doc-view");
  useCodeWorkspaceStore.getState().ensureInstance("ws-doc-view");
});

afterEach(cleanup);

describe("WorkspaceDocumentView (TASK-05 / TASK-07)", () => {
  it("provides distinct per-group pdfSurface DOM elements when two different PDFs render side by side", async () => {
    const pdfA: WorkspaceGroupEntry = {
      entryKey: "root:r1:docs/a.pdf",
      ref: { kind: "root", rootId: "r1", path: "docs/a.pdf" },
      path: "/atlas/docs/a.pdf",
      docKey: "/atlas/docs/a.pdf",
      title: "a.pdf",
      subtitle: "docs/a.pdf",
      editor: "module",
      fileKind: "pdf",
    };
    const pdfB: WorkspaceGroupEntry = {
      entryKey: "root:r1:docs/b.pdf",
      ref: { kind: "root", rootId: "r1", path: "docs/b.pdf" },
      path: "/atlas/docs/b.pdf",
      docKey: "/atlas/docs/b.pdf",
      title: "b.pdf",
      subtitle: "docs/b.pdf",
      editor: "module",
      fileKind: "pdf",
    };

    render(
      <div>
        <WorkspaceDocumentView entry={pdfA} groupId="g-left" viewId="view-a" workspaceInstanceId="ws-doc-view" visible isActiveGroup />
        <WorkspaceDocumentView entry={pdfB} groupId="g-right" viewId="view-b" workspaceInstanceId="ws-doc-view" visible isActiveGroup={false} />
      </div>,
    );

    const surfaces = screen.getAllByTestId("workspace-pdf-group-surface");
    expect(surfaces).toHaveLength(2);
    expect(surfaces[0]).not.toBe(surfaces[1]);
    expect(surfaces[0].getAttribute("data-group-id")).toBe("g-left");
    expect(surfaces[1].getAttribute("data-group-id")).toBe("g-right");

    await waitFor(() => {
      const latestA = [...viewerSpy.calls].reverse().find((c) => c.path === "/atlas/docs/a.pdf");
      const latestB = [...viewerSpy.calls].reverse().find((c) => c.path === "/atlas/docs/b.pdf");
      expect(latestA?.pdfSurface).toBe(surfaces[0]);
      expect(latestB?.pdfSurface).toBe(surfaces[1]);
      expect(latestA?.embeddedInWorkspace).toBe(true);
    });
  });

  it("blocks unsupported binary files from writable text editors and exposes system/explorer actions", () => {
    const binEntry: WorkspaceGroupEntry = {
      entryKey: "root:r1:firmware.bin",
      ref: { kind: "root", rootId: "r1", path: "firmware.bin" },
      path: "/atlas/firmware.bin",
      docKey: "/atlas/firmware.bin",
      title: "firmware.bin",
      subtitle: "firmware.bin",
      editor: "module",
      fileKind: "binary",
      unsupportedBinary: true,
      readOnlyReason: "Unsupported binary file",
    };
    render(
      <WorkspaceDocumentView entry={binEntry} groupId="primary" viewId="view-bin" workspaceInstanceId="ws-doc-view" visible isActiveGroup />,
    );
    expect(screen.getByTestId("workspace-editor-view").getAttribute("data-editor-kind")).toBe("module");
    expect(screen.getByTestId("workspace-binary-open-system")).toBeTruthy();
    expect(screen.getByTestId("workspace-binary-reveal-explorer")).toBeTruthy();
    expect(screen.queryByTestId("mock-viewer-content")).toBeNull();
  });

  it("locates and activates the original owning group for duplicate module views", () => {
    const entry: WorkspaceGroupEntry = {
      entryKey: "root:r1:docs/guide.pdf",
      ref: { kind: "root", rootId: "r1", path: "docs/guide.pdf" },
      path: "/atlas/docs/guide.pdf",
      docKey: "/atlas/docs/guide.pdf",
      title: "guide.pdf",
      subtitle: "docs/guide.pdf",
      editor: "module",
      fileKind: "pdf",
    };
    const store = useCodeWorkspaceStore.getState();
    store.updateEditorGroup("ws-doc-view", "primary", (g) => ({ ...g, openOrder: [entry.entryKey], activeKey: entry.entryKey }));
    store.splitLayoutLeaf("ws-doc-view", "primary", "vertical", entry.entryKey);
    const afterSplit = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), "ws-doc-view");
    const duplicateGroupId = afterSplit.activeEditorGroupId;
    expect(duplicateGroupId).not.toBe("primary");

    render(
      <WorkspaceDocumentView entry={entry} groupId={duplicateGroupId} viewId="view-dup" workspaceInstanceId="ws-doc-view" visible isActiveGroup />,
    );
    fireEvent.click(screen.getByTestId("trigger-locate-original"));
    const finalUi = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), "ws-doc-view");
    expect(finalUi.activeEditorGroupId).toBe("primary");
  });
});
