import { useEffect, useRef, type RefObject } from "react";
import { create } from "zustand";
import { documentPathKey } from "../../lib/openFile/pathIdentity";
import { resolvePathInput } from "../../lib/pathCompletion";
import { basename, effectiveFileType, parentPath, sftpStat, type FsSide } from "../../lib/sftp";
import { useSftpStore } from "../../stores/sftpStore";
import { useAppStore } from "../../stores/appStore";

interface Reveal {
  path: string;
  cwd?: string | null;
  localPaths?: string[];
  finish?: (success: boolean) => void;
}
const useRequests = create<Record<string, Reveal>>(() => ({}));

export function requestFileReveal(id: string, side: FsSide, path: string, cwd?: string | null) {
  const key = side + id;
  useRequests.getState()[key]?.finish?.(false);
  useRequests.setState({ [key]: { path, cwd } });
}

/** Acknowledge only the requested listing/selection. A closed or disconnected
 * pane may never mount, so the request also has an abortable deadline. */
export function revealAndWait(id: string, side: FsSide, path: string, signal: AbortSignal, cwd?: string | null) {
  return waitForReveal(id, side, { path, cwd }, signal);
}

export function revealLocalFiles(id: string, paths: string[], signal: AbortSignal) {
  return waitForReveal(id, "local", { path: paths[0], localPaths: paths }, signal);
}

function waitForReveal(id: string, side: FsSide, target: Reveal, signal: AbortSignal) {
  return new Promise<void>((resolve, reject) => {
    const key = side + id;
    const cancel = () => discard(key, request);
    const timer = window.setTimeout(cancel, 15000);
    const request: Reveal = {
      ...target,
      finish(success) {
        window.clearTimeout(timer);
        signal.removeEventListener("abort", cancel);
        if (success) resolve();
        else reject(new Error("reveal-failed"));
      },
    };
    useRequests.getState()[key]?.finish?.(false);
    useRequests.setState({ [key]: request });
    if (signal.aborted) cancel();
    else signal.addEventListener("abort", cancel, { once: true });
  });
}

function discard(key: string, request: Reveal, success = false) {
  if (useRequests.getState()[key] !== request) return;
  const pending = { ...useRequests.getState() };
  delete pending[key];
  useRequests.setState(pending, true);
  request.finish?.(success);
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
          const loaded = pane();
          return current() && loaded && !loaded.loading && !loaded.error
            && documentPathKey(loaded.path) === documentPathKey(path);
        }
      }
      clear.current?.("");
      if (side === "remote") await store.navigate(id, side, parentPath(path));
      const loaded = pane();
      if (!current() || !loaded || loaded.loading || loaded.error) return;
      if (side === "remote" && loaded.path !== parentPath(path)) return;
      if (request.localPaths) {
        const wanted = new Set(request.localPaths.map(documentPathKey));
        const found = loaded.entries.filter((item) => wanted.has(documentPathKey(item.path)));
        if (found.length) store.setSelection(id, side, found.map((item) => item.path), found.some((item) => item.isHidden));
        return found.length === wanted.size;
      }
      const entry = loaded.entries.find((item) => item.name === basename(path));
      if (!entry || (side === "local" && request.finish && documentPathKey(entry.path) !== documentPathKey(path))) return;
      if (entry.isHidden && !loaded.showHidden) store.toggleHidden(id, side);
      store.setSelection(id, side, [entry.path]);
      if (side === "remote") requestAnimationFrame(() => {
        if (!pane()?.selection.includes(entry.path)) return;
        const row = list.current?.querySelector<HTMLElement>("tr[data-selected=true]");
        row?.scrollIntoView?.({ block: "nearest" });
      });
      return pane()?.selection.includes(entry.path);
    };
    if (attached && ready) void Promise.resolve().then(reveal).then((success) => {
      if (current()) discard(key, request, !!success);
    }, (error) => {
      if (!current()) return;
      if (!request.finish) useAppStore.getState().setStatusMessage(String(error));
      discard(key, request);
    });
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
