import type { DocumentPreference } from "../lib/openFile/documentPolicy";
import { localHtmlAccessStub } from "./localHtmlAccessStub";
import { emitTo } from "./tauri-event";

// A renderer model has no exclusive profile lease. It can exercise a
// pending explicit choice and a previously committed readback only.
const KEY = "taomni.core.localDocument.v1";

function read(): DocumentPreference {
  const raw = localStorage.getItem(KEY);
  if (raw === null) {
    return { revision: "pending:0", stored: false, scripts: false, migration: "pending", authorScriptsAllowed: false };
  }
  const item = JSON.parse(raw);
  if (!item || typeof item.scripts !== "boolean" || !Number.isSafeInteger(item.revision) || item.revision < 1 ||
      !["pending", "migrated", "no-source", "conflict", "invalid", "unreadable"].includes(item.migration)) {
    throw new Error("DOCUMENT_POLICY_STORAGE");
  }
  const source = item.migration === "pending" ? "pending" : "document";
  return {
    revision: `${source}:${item.revision}`, stored: true, scripts: item.scripts,
    migration: item.migration, authorScriptsAllowed: false,
  };
}

export function documentPolicyStub(input: unknown) {
  if (!input || typeof input !== "object") throw new Error("DOCUMENT_POLICY_DENIED");
  const args = input as Record<string, unknown>;
  if (args.op === "readAccess" || args.op === "saveAccess") return localHtmlAccessStub(args);
  if (args.op === "read" && Object.keys(args).length === 1) return { accepted: true, preference: read() };
  if (args.op !== "save" || Object.keys(args).length !== 4 || typeof args.expected !== "string" ||
      typeof args.scripts !== "boolean" || typeof args.confirmed !== "boolean" || (args.scripts && !args.confirmed)) {
    throw new Error("DOCUMENT_POLICY_DENIED");
  }
  const previous = read();
  if (previous.revision !== args.expected) return { accepted: false, preference: previous };
  const revision = Number(previous.revision.split(":")[1]) + 1;
  if (!Number.isSafeInteger(revision)) throw new Error("DOCUMENT_POLICY_STORAGE");
  localStorage.setItem(KEY, JSON.stringify({ scripts: args.scripts, revision, migration: previous.migration }));
  const preference = read();
  void emitTo("*", "core://document-policy", null);
  return { accepted: true, preference };
}
