import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { readLegacyDocumentEvidence } from "./legacyDocumentEvidence";

const statuses = [
  "pending", "needs-evidence", "staged", "migrated", "no-source", "conflict", "invalid", "unreadable",
] as const;

export interface DocumentPreference {
  revision: string;
  scripts: boolean;
  stored: boolean;
  migration: typeof statuses[number];
  // A stored choice is not an authorization. The renderer cannot turn
  // this into an execution permission, even on reload.
  authorScriptsAllowed: false;
}

interface Response {
  accepted: boolean;
  preference: DocumentPreference;
}

/** Never expose the native window, application generation or Vault epoch
 * in the DOM. Keep the trailing SQLite number as text across IPC. */
export function documentPreferenceVersion(value: DocumentPreference): string {
  const version = /(?:^|:)(pending|document):(0|[1-9][0-9]{0,18})$/.exec(value.revision);
  const pending = ["pending", "needs-evidence", "staged"].includes(value.migration);
  if (!version || pending !== (version[1] === "pending") || (version[2] === "0") !== !value.stored ||
      (!pending && !value.stored) || BigInt(version[2]) > 9223372036854775807n) {
    throw new Error("DOCUMENT_POLICY_STORAGE");
  }
  return version[2];
}

async function send(request: Record<string, unknown>): Promise<Response> {
  const reply = await invoke<Response>("core_document_policy", { request });
  const value = reply?.preference;
  if (!value || typeof reply.accepted !== "boolean" || typeof value.scripts !== "boolean" ||
      typeof value.stored !== "boolean" || value.authorScriptsAllowed !== false ||
      !statuses.includes(value.migration) || typeof value.revision !== "string" ||
      !value.revision || value.revision.length > 256 || (value.scripts && !value.stored)) {
    throw new Error("DOCUMENT_POLICY_STORAGE");
  }
  documentPreferenceVersion(value);
  return {
    accepted: reply.accepted,
    preference: {
      scripts: value.scripts, stored: value.stored, revision: value.revision,
      migration: value.migration, authorScriptsAllowed: false,
    },
  };
}

/** A passive legacy preview cannot queue or start the migration. */
export async function readDocumentPreference(): Promise<DocumentPreference> {
  const reply = await send({ op: "read" });
  if (!reply.accepted) throw new Error("DOCUMENT_POLICY_STORAGE");
  return reply.preference;
}

/** The native writer gate is authoritative. While legacy writers remain
 * active the response is pending, and neither old key is even accessed.
 * After retirement, Core consumes the staged observation only under the
 * next startup's exclusive leases, before opening the shared runtime. */
export async function prepareDocumentPreference(
  current: () => boolean,
  observe = () => readLegacyDocumentEvidence(key => localStorage.getItem(key)),
): Promise<DocumentPreference> {
  const saved = await readDocumentPreference();
  if (saved.migration !== "needs-evidence" || !current()) return saved;
  const evidence = observe();
  if (!current()) return saved;
  const reply = await send({ op: "stage", expected: saved.revision, evidence });
  if (reply.preference.migration === "needs-evidence") throw new Error("DOCUMENT_POLICY_STORAGE");
  return reply.preference;
}

export async function saveDocumentPreference(
  expected: string, scripts: boolean, confirmed: boolean,
): Promise<Response> {
  if (scripts && !confirmed) throw new Error("DOCUMENT_POLICY_DENIED");
  const result = await send({ op: "save", expected, scripts, confirmed });
  const saved = result.preference;
  if (result.accepted && (!saved.stored || saved.scripts !== scripts || saved.revision === expected)) {
    throw new Error("DOCUMENT_POLICY_STORAGE");
  }
  return result;
}

export async function listenDocumentPreference(refresh: () => void) {
  // Both fields share a revision once the policy has been committed.
  const subscriptions = await Promise.allSettled([
    listen("core://document-policy", refresh),
    listen("core://web-link-policy", refresh),
  ]);
  return () => {
    for (const sub of subscriptions) if (sub.status === "fulfilled") sub.value?.();
  };
}
