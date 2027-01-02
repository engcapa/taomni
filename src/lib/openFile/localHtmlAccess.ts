import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { LocalHtmlOwner } from "./localHtmlOwner";

export interface LocalHtmlAccess {
  readonly scripts: boolean;
  readonly network: boolean;
  readonly resources: boolean;
}

export interface AccessReceipt {
  readonly revision: string;
  readonly access: LocalHtmlAccess;
}

export interface AccessReply extends AccessReceipt {
  readonly accepted: boolean;
}

const STORAGE = "DOCUMENT_POLICY_STORAGE";

export function validLocalHtmlAccess(input: unknown): input is LocalHtmlAccess {
  if (!input || typeof input !== "object" || Array.isArray(input)) return false;
  const value = input as Record<string, unknown>;
  return Object.keys(value).length === 3 && typeof value.network === "boolean" &&
    typeof value.resources === "boolean" && typeof value.scripts === "boolean";
}

function version(revision: unknown) {
  const value = typeof revision === "string" && revision.length <= 256 &&
    /(?:^|:)access:(0|[1-9][0-9]{0,18})$/.exec(revision);
  if (!value || BigInt(value[1]) > 9223372036854775807n) throw new Error(STORAGE);
  return BigInt(value[1]);
}

export function grantsAccess(before: LocalHtmlAccess, after: LocalHtmlAccess) {
  return (!before.scripts && after.scripts) || (!before.network && after.network) ||
    (!before.resources && after.resources);
}

export function sameAccess(one: LocalHtmlAccess, other: LocalHtmlAccess) {
  return one.network === other.network && one.resources === other.resources && one.scripts === other.scripts;
}

async function send(request: Record<string, unknown>): Promise<AccessReply> {
  const reply = await invoke<AccessReply>("core_document_policy", { request });
  if (!reply || typeof reply.accepted !== "boolean" || !validLocalHtmlAccess(reply.access)) {
    throw new Error(STORAGE);
  }
  version(reply.revision);
  return { accepted: reply.accepted, access: reply.access, revision: reply.revision };
}

export async function readLocalHtmlAccess(): Promise<AccessReceipt> {
  const { accepted, access, revision } = await send({ op: "readAccess" });
  if (!accepted) throw new Error(STORAGE);
  return { access, revision };
}

export async function saveLocalHtmlAccess(
  saved: AccessReceipt, access: LocalHtmlAccess, confirmed: boolean,
): Promise<AccessReply> {
  if (!validLocalHtmlAccess(access) || (grantsAccess(saved.access, access) && !confirmed)) {
    throw new Error("DOCUMENT_POLICY_DENIED");
  }
  const previous = version(saved.revision);
  const result = await send({ op: "saveAccess", expected: saved.revision, access, confirmed });
  if (result.accepted && (!sameAccess(result.access, access) ||
      version(result.revision) !== previous + (sameAccess(saved.access, access) ? 0n : 1n) ||
      result.revision.slice(0, result.revision.lastIndexOf(":")) !== saved.revision.slice(0, saved.revision.lastIndexOf(":")))) {
    throw new Error(STORAGE);
  }
  return result;
}

// A wakeup conveys no permission. Each recipient reads its own native lease.
export function listenLocalHtmlAccess(refresh: (revoked: boolean) => void) {
  return listen<boolean>("core://local-html-access", event => refresh(event.payload !== false));
}

export function trackLocalHtmlAccess(owner: LocalHtmlOwner) {
  let disposed = false;
  let stop: (() => void) | undefined;
  const sync = (revoked = false) => { if (!disposed) void owner.refreshAccess(revoked); };
  const focus = () => sync();
  window.addEventListener("focus", focus);
  void listenLocalHtmlAccess(sync).then(unlisten => {
    if (disposed) unlisten();
    else {
      stop = unlisten;
      sync();
    }
  }).catch(() => { /* Check the current lease again on focus. */ });
  return () => {
    disposed = true;
    window.removeEventListener("focus", focus);
    stop?.();
  };
}
