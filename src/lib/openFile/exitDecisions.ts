/** Versions whose discard belongs to the browser until the app exit commits. */
let active: { operationId: string; versions: Map<string, number> } | null = null;
let offline: { operationId: string; versions: ReadonlyMap<string, number> } | null = null;

export function holdOfflineExit(operationId: string, versions: ReadonlyMap<string, number>) {
  offline = { operationId, versions };
}

export function dropOfflineExit(operationId: string) {
  if (offline?.operationId === operationId) offline = null;
}

export function holdBrowserExit(operationId: string, decisions: { key: string; editVersion: number }[]) {
  active = { operationId, versions: new Map(decisions.map((d) => [d.key, d.editVersion])) };
}

export function dropBrowserExit() {
  active = null;
}

export function browserExitOperationId() {
  return active?.operationId;
}

export function browserOwnsExitDecision(key: string, revision: number | undefined) {
  return revision !== undefined && active?.versions.get(key) === revision;
}

export function documentOwnsExitDecision(key: string, revision: number | undefined) {
  return browserOwnsExitDecision(key, revision)
    || (revision !== undefined && offline?.versions.get(key) === revision);
}
