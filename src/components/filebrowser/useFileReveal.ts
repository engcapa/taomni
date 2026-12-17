import { useEffect, useRef, type RefObject } from "react";
import { create } from "zustand";
import { resolvePathInput } from "../../lib/pathCompletion";
import { basename, effectiveFileType, parentPath, sftpStat, type FsSide } from "../../lib/sftp";
import { useSftpStore } from "../../stores/sftpStore";
import { useAppStore } from "../../stores/appStore";

interface Reveal { path: string; cwd?: string | null }
const useRequests = create<Record<string, Reveal>>(() => ({}));

export function requestFileReveal(id: string, side: FsSide, path: string, cwd?: string | null) {
  useRequests.setState({ [side + id]: { path, cwd } });
}

function discard(key: string, request: Reveal) {
  if (useRequests.getState()[key] !== request) return;
  const pending = { ...useRequests.getState() };
  delete pending[key];
  useRequests.setState(pending, true);
}

/** Wait for the first listing. A newer request, a manual navigation or closing the pane wins. */
export function useFileReveal(id: string, side: FsSide, ready: boolean,
  list: RefObject<HTMLElement | null>, filter?: (value: string) => void) {
  const attached = useSftpStore((state) => state.sessions[id]?.attached);
  const key = side + id;
  const request = useRequests((requests) => requests[key]);
  const clear = useRef(filter);
  clear.current = filter;
  useEffect(() => {
    if (!request) return;
    const cancel = () => discard(key, request);
    let disposed = false;
    const current = () => !disposed && useRequests.getState()[key] === request;
    const reveal = async () => {
      const store = useSftpStore.getState();
      const session = store.sessions[id];
      if (!session || !current()) return;
      const pane = () => useSftpStore.getState().sessions[id]?.[side];
      const original = session[side];
      let path = request.path;
      if (side === "remote") {
        path = resolvePathInput(path, request.cwd || session.homeDir || "/", session.homeDir);
        const entry = await sftpStat(id, path, side);
        if (!current() || pane() !== original) return;
        if (effectiveFileType(entry) === "dir") {
          clear.current?.("");
          await store.navigate(id, side, path);
          return;
        }
      }
      clear.current?.("");
      if (side === "remote") await store.navigate(id, side, parentPath(path));
      const loaded = pane();
      if (!current() || !loaded || loaded.loading || loaded.error) return;
      if (side === "remote" && loaded.path !== parentPath(path)) return;
      const entry = loaded.entries.find((item) => item.name === basename(path));
      if (!entry) return;
      if (entry.isHidden && !loaded.showHidden) store.toggleHidden(id, side);
      store.setSelection(id, side, [entry.path]);
      if (side === "remote") requestAnimationFrame(() => {
        if (!pane()?.selection.includes(entry.path)) return;
        const row = list.current?.querySelector<HTMLElement>("tr[data-selected=true]");
        row?.scrollIntoView?.({ block: "nearest" });
      });
    };
    if (attached && ready) void Promise.resolve().then(reveal).catch((error) => {
      if (current()) useAppStore.getState().setStatusMessage(String(error));
    }).finally(() => { if (current()) cancel(); });
    return () => { disposed = true; };
  }, [id, side, key, ready, request, list, attached]);
  useEffect(() => () => {
    const pending = useRequests.getState()[key];
    if (!pending) return;
    queueMicrotask(() => {
      if (!list.current) discard(key, pending);
    });
  }, [key, list]);
}
