/** Versions whose discard belongs to the browser until the app exit commits. */
let active: { operationId: string; versions: Map<string, number> } | null = null;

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
