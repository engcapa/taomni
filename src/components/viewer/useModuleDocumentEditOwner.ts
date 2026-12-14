import { createContext, useContext, useEffect, useId, useSyncExternalStore } from "react";
import { documentPathKey } from "../../lib/openFile/pathIdentity";

interface DocumentSessionRecord {
  hosts: Set<string>;
  eligibleHosts: Set<string>;
  ownerHostId: string | null;
  dismissedDraftVersion: string | null;
  busyOps: Set<string>;
  unlocked: boolean;
}

const sessions = new Map<string, DocumentSessionRecord>();
const listeners = new Set<() => void>();

export const CraftDocumentHostContext = createContext<string | null>(null);

function emit(): void {
  for (const listener of Array.from(listeners)) {
    listener();
  }
}

export function subscribeModuleDocumentSessions(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function moduleDocumentSessionKey(path: string, slug: string): string {
  return `${slug}:${documentPathKey(path)}`;
}

function getOrCreateSession(key: string): DocumentSessionRecord {
  let record = sessions.get(key);
  if (!record) {
    record = {
      hosts: new Set(),
      eligibleHosts: new Set(),
      ownerHostId: null,
      dismissedDraftVersion: null,
      busyOps: new Set(),
      unlocked: false,
    };
    sessions.set(key, record);
  }
  return record;
}

function pruneSessionIfEmpty(key: string, record: DocumentSessionRecord): void {
  if (record.hosts.size === 0 && record.busyOps.size === 0) {
    sessions.delete(key);
  }
}

export function registerDocumentHost(key: string, hostId: string, eligible: boolean): void {
  const record = getOrCreateSession(key);
  const prevOwner = record.ownerHostId;
  const hadHost = record.hosts.has(hostId);
  const hadEligible = record.eligibleHosts.has(hostId);

  record.hosts.add(hostId);
  if (eligible) {
    record.eligibleHosts.add(hostId);
    if (!record.ownerHostId) {
      record.ownerHostId = hostId;
    }
  } else {
    record.eligibleHosts.delete(hostId);
    if (record.ownerHostId === hostId) {
      record.ownerHostId = record.eligibleHosts.values().next().value ?? null;
    }
  }

  if (!hadHost || hadEligible !== eligible || prevOwner !== record.ownerHostId) {
    emit();
  }
}

export function unregisterDocumentHost(key: string, hostId: string): void {
  const record = sessions.get(key);
  if (!record) return;
  const removedHost = record.hosts.delete(hostId);
  const removedEligible = record.eligibleHosts.delete(hostId);
  if (!removedHost && !removedEligible) return;

  if (record.ownerHostId === hostId) {
    record.ownerHostId = record.eligibleHosts.values().next().value ?? null;
  }
  if (record.hosts.size === 0) {
    record.unlocked = false;
  }
  pruneSessionIfEmpty(key, record);
  emit();
}

export function handoffDocumentEditOwner(key: string, nextHostId: string): boolean {
  const record = sessions.get(key);
  if (!record || !record.eligibleHosts.has(nextHostId)) return false;
  if (record.ownerHostId === nextHostId) return true;
  record.ownerHostId = nextHostId;
  emit();
  return true;
}

export function setDocumentBusyOperation(key: string, opId: string, busy: boolean): void {
  if (busy) {
    const record = getOrCreateSession(key);
    const before = record.busyOps.size;
    record.busyOps.add(opId);
    if (record.busyOps.size !== before) emit();
    return;
  }
  const record = sessions.get(key);
  if (!record) return;
  if (record.busyOps.delete(opId)) {
    pruneSessionIfEmpty(key, record);
    emit();
  }
}

export function setDocumentUnlockedState(key: string, unlocked: boolean): void {
  if (!unlocked) {
    const record = sessions.get(key);
    if (!record || !record.unlocked) return;
    record.unlocked = false;
    pruneSessionIfEmpty(key, record);
    emit();
    return;
  }
  const record = getOrCreateSession(key);
  if (record.unlocked) return;
  record.unlocked = true;
  emit();
}

export function markDraftVersionDismissed(key: string, version: string): void {
  const record = getOrCreateSession(key);
  if (record.dismissedDraftVersion === version) return;
  record.dismissedDraftVersion = version;
  emit();
}

export function isDraftVersionDismissed(key: string, version: string): boolean {
  const record = sessions.get(key);
  return Boolean(record && version && record.dismissedDraftVersion === version);
}

export function isCraftDocumentProtected(path: string, slug: string, hostId?: string): boolean {
  if (!slug || !path) return false;
  const record = sessions.get(moduleDocumentSessionKey(path, slug));
  if (!record) return false;
  if (record.busyOps.size > 0) return true;
  if (record.unlocked) return true;
  if (hostId && record.hosts.size > 1 && record.ownerHostId === hostId) {
    return true;
  }
  return false;
}

export function getDocumentSessionHostCountForTests(path: string, slug: string): number {
  return sessions.get(moduleDocumentSessionKey(path, slug))?.hosts.size ?? 0;
}

export function resetModuleDocumentEditOwnersForTests(): void {
  sessions.clear();
  emit();
}

export function useModuleDocumentEditOwner(
  path: string,
  slug: string,
  eligible: boolean,
  explicitHostId?: string,
): boolean | undefined {
  const inheritedHostId = useContext(CraftDocumentHostContext);
  const fallbackHostId = useId();
  const hostId = explicitHostId ?? inheritedHostId ?? fallbackHostId;
  const key = moduleDocumentSessionKey(path, slug);

  useEffect(() => {
    if (!slug || !path) return;
    registerDocumentHost(key, hostId, eligible);
    return () => {
      // Only release ownership when this component owns its own hostId (not managed by an enclosing CraftSandboxHost).
      if (!inheritedHostId && !explicitHostId) {
        unregisterDocumentHost(key, hostId);
      }
    };
  }, [eligible, explicitHostId, hostId, inheritedHostId, key, path, slug]);

  return useSyncExternalStore(subscribeModuleDocumentSessions, () => {
    if (!eligible) return false;
    const record = sessions.get(key);
    if (!record || !record.eligibleHosts.has(hostId)) return undefined;
    return record.ownerHostId === hostId;
  });
}
