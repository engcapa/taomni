/** Browser QA projects use a disposable VFS and no actual native profile. */
import { grantsAccess, sameAccess, validLocalHtmlAccess, type AccessReceipt } from "../lib/openFile/localHtmlAccess";
import { emitTo } from "./tauri-event";

const KEY = "taomni.core.localHtmlAccess.v1";
const INVALID = "DOCUMENT_POLICY_STORAGE";

export function readLocalHtmlAccessStub(): AccessReceipt {
  const raw = localStorage.getItem(KEY);
  if (raw === null) {
    return { revision: "access:0", access: { network: true, scripts: true, resources: true } };
  }
  const item = JSON.parse(raw);
  if (!item || !Number.isSafeInteger(item.revision) || item.revision < 1 || !validLocalHtmlAccess(item.access)) {
    throw new Error(INVALID);
  }
  return { revision: `access:${item.revision}`, access: item.access };
}

export function localHtmlAccessStub(args: Record<string, unknown>) {
  const previous = readLocalHtmlAccessStub();
  if (args.op === "readAccess" && Object.keys(args).length === 1) return { accepted: true, ...previous };
  if (args.op !== "saveAccess" || Object.keys(args).length !== 4 ||
    typeof args.expected !== "string" || !validLocalHtmlAccess(args.access) || typeof args.confirmed !== "boolean") {
    throw new Error("DOCUMENT_POLICY_DENIED");
  }
  if (args.expected !== previous.revision) return { accepted: false, ...previous };
  if (!args.confirmed && grantsAccess(previous.access, args.access)) throw new Error("DOCUMENT_POLICY_DENIED");
  if (sameAccess(previous.access, args.access)) return { accepted: true, ...previous };
  const revision = Number(previous.revision.split(":")[1]) + 1;
  if (!Number.isSafeInteger(revision)) throw new Error(INVALID);
  localStorage.setItem(KEY, JSON.stringify({ revision, access: args.access }));
  void emitTo("*", "core://local-html-access", grantsAccess(args.access, previous.access));
  return { accepted: true, ...readLocalHtmlAccessStub() };
}
