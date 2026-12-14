import { useLayoutEffect, useRef } from "react";
import type { DocumentDraftVersion, DocumentEditLease } from "../../lib/openFile/documentEdit";
import { documentPathKey } from "../../lib/openFile/pathIdentity";
import { useDocumentStore } from "../../stores/documentStore";
import type { FileViewerTabInfo } from "../../types";
import { useLiveWindow } from "../detached/liveWindowContext";
import { isCraftDocumentProtected } from "./useModuleDocumentEditOwner";
import { useViewerLabels } from "./viewerLabels";

interface Transfer {
  path: string;
  version: DocumentDraftVersion;
}

/** Only transfer a draft the initiating editor has explicitly checkpointed. */
export function useModuleWindowTransfer(viewer: FileViewerTabInfo, slug: string, lease?: DocumentEditLease) {
  const live = useLiveWindow();
  const guards = live?.guards;
  const pending = useRef<Transfer | null>(null);
  const label = useViewerLabels();
  useLayoutEffect(() => {
    if (!guards) return;
    let current = true;
    const prepare = async () => {
      const path = viewer.path;
      pending.current = null;
      if (isCraftDocumentProtected(path, slug)) {
        throw new Error(label("请先完成当前操作或关闭已解锁的文档。", "Finish the current operation or close the unlocked document first."));
      }
      const draft = useDocumentStore.getState().moduleDrafts[documentPathKey(path)];
      if (!draft || (draft.owner && draft.owner !== viewer)) return;
      const unavailable = label("请先保存当前文档，再移动窗口。", "Save this document before moving it to another window.");
      if (!lease?.drafts || !draft.keep || !await draft.keep()) throw new Error(unavailable);
      const entries = await lease.drafts.list();
      const version = entries.find((entry) => entry.draftId === lease.drafts?.id)?.version;
      if (!version || !current || useDocumentStore.getState().moduleDrafts[documentPathKey(path)] !== draft) {
        throw new Error(unavailable);
      }
      // Check the bytes before relinquishing the existing sandbox.
      await lease.drafts.read(version);
      if (!current) throw new Error(unavailable);
      pending.current = { path, version };
    };
    guards.add(prepare);
    return () => { current = false; guards.delete(prepare); };
  }, [guards, label, lease, slug, viewer]);
  return { destination: live?.child, pending };
}
