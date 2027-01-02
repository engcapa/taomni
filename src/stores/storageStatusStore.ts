import { useEffect, useSyncExternalStore } from "react";
import { storage, type StorageStatus } from "../lib/storage";
import { watchStorage } from "../lib/storageSignals";

type Listener = () => void;
type Snapshot = { status?: StorageStatus; failed: boolean; offline: boolean };
type Target = { connection: string; id: string };

let pending: Target | undefined;
export const readStorageTarget = () => pending;
export function consumeStorageTarget() {
  const target = pending;
  pending = undefined;
  return target;
}

export function selectStorageTarget(target?: Target) {
  pending = target;
  if (target) window.dispatchEvent(new Event("taomni:storage-target"));
}

// A module instance belongs to exactly one WebView. No store or renderer
// callback can start a pass as a side effect of reading storage_status.
const listeners = new Set<Listener>();
const getSnapshot = () => snapshot;
const empty = (): Snapshot => ({ failed: false, offline: !navigator.onLine });
let snapshot = empty();
let unsubscribe: (() => void) | undefined;
let session = 0;
let request = 0;
let inFlight: Promise<void> | undefined;
let progressReaders = 0;
let timer: number | undefined;

function scheduleProgress() {
  window.clearTimeout(timer);
  timer = undefined;
  const active = snapshot.status?.active;
  if (!listeners.size || !progressReaders || !active || active.purpose === "probe" ||
    document.hidden || snapshot.failed || inFlight) return;
  timer = window.setTimeout(refresh, 750);
}

function publish(next: Snapshot) {
  snapshot = next;
  listeners.forEach((listener) => listener());
}

async function readLatest() {
  while (listeners.size) {
    const lifecycle = session;
    const generation = request;
    try {
      const status = await storage.status();
      if (lifecycle === session && request === generation) {
        if (!status) throw new Error("STORAGE_UNAVAILABLE");
        publish({ ...snapshot, status, failed: false });
      }
    } catch {
      // Keep a pinned operation visible, but require explicit retry and
      // never substitute a fresh empty list for temporarily unavailable data.
      if (lifecycle === session && request === generation) publish({ ...snapshot, failed: true });
    }
    if (generation === request) break;
  }
  // Clear the slot in the same microtask as the final generation check.
  // A signal queued between the check and a Promise.finally would be lost.
  inFlight = undefined;
  scheduleProgress();
}

function refresh(): Promise<void> {
  if (!listeners.size) return Promise.resolve();
  request++;
  if (!inFlight) {
    window.clearTimeout(timer);
    inFlight = readLatest();
  }
  return inFlight;
}

function online() { publish({ ...snapshot, offline: false }); }
function offline() { publish({ ...snapshot, offline: true }); }

function subscribe(listener: Listener) {
  listeners.add(listener);
  if (listeners.size === 1) {
    unsubscribe = watchStorage(() => void refresh());
    window.addEventListener("offline", offline);
    window.addEventListener("online", online);
    document.addEventListener("visibilitychange", scheduleProgress);
    void refresh();
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size) return;
    session++;
    unsubscribe?.();
    unsubscribe = undefined;
    window.removeEventListener("offline", offline);
    window.removeEventListener("online", online);
    document.removeEventListener("visibilitychange", scheduleProgress);
    window.clearTimeout(timer);
    snapshot = empty();
  };
}

export function useStorageStatus() {
  return { ...useSyncExternalStore(subscribe, getSnapshot), refresh };
}

// Only rendered task detail surfaces need byte-level updates. Start, finish,
// transitions to real data transfer and errors arrive as native events.
export function useStorageProgress(visible: boolean) {
  useEffect(() => {
    if (!visible) return;
    progressReaders++;
    scheduleProgress();
    return () => { progressReaders--; scheduleProgress(); };
  }, [visible]);
}
