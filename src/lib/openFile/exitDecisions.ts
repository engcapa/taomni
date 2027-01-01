/** Only the exact pending offline edit may skip the later viewer prompt. */
let offline: { operationId: string; versions: ReadonlyMap<string, number> } | null = null;

export function holdOfflineExit(operationId: string, versions: ReadonlyMap<string, number>) {
  offline = { operationId, versions };
}

export function dropOfflineExit(operationId: string) {
  if (offline?.operationId === operationId) offline = null;
}

export function documentOwnsExitDecision(key: string, revision: number | undefined) {
  return revision !== undefined && offline?.versions.get(key) === revision;
}
