import { orchestrationRequest } from "./ipc";
import { singleResult } from "./singleResult";

type Entry = { kind: "regular-file" | "directory"; name: string };
export interface DirectoryPage {
  entries: Entry[];
  path: string;
  offset: number;
  nextOffset: number | null;
  review: string;
}

export type DirectoryTarget = { runId: string; taskId: string; dispatchId: string };
export type DirectoryRequest = DirectoryTarget & { path: string; offset?: number; review?: string };

const bytes = new TextEncoder();
const unsafe = /[\\/:\p{Cc}\p{Cs}\u061c\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff]/u;
const confidential = /^(?:id_rsa|id_ecdsa|id_ed25519|credentials(?:\.json)?|authorized_keys|secrets\.json|kubeconfig|netrc|passwd|shadow)$|\.(?:pem|p12|pfx|key|jks|kdbx|env|keystore)$/i;

function safeName(value: unknown): value is string {
  return typeof value === "string" && value !== "" && value === value.trim()
    && !value.startsWith(".") && !value.endsWith(".") && !unsafe.test(value)
    && !confidential.test(value) && bytes.encode(value).length <= 255;
}

export function safeDirectory(path: string) {
  return path === "." || (bytes.encode(path).length <= 1024 && path.split("/").every(safeName));
}

function before(a: string, b: string) {
  // Sort in UTF-8 byte order, including supplementary-plane characters.
  const left = bytes.encode(a);
  const right = bytes.encode(b);
  for (let i = 0; i < Math.min(left.length, right.length); i++) {
    if (left[i] !== right[i]) return left[i] < right[i];
  }
  return left.length < right.length;
}

export function parseDirectory(raw: unknown, request: DirectoryRequest): DirectoryPage | null {
  const view = raw as DirectoryPage & DirectoryTarget & { action: string };
  const offset = request.offset ?? 0;
  if (!view || Object.keys(view).length !== 9 || view.action !== "fs.list"
    || view.path !== request.path || view.runId !== request.runId || view.taskId !== request.taskId
    || view.dispatchId !== request.dispatchId || !safeDirectory(view.path)
    || !Number.isInteger(offset) || offset < 0 || offset >= 1024 || offset % 32 !== 0 || view.offset !== offset
    || typeof view.review !== "string" || !/^[a-f0-9]{64}$/.test(view.review)
    || (offset ? request.review !== view.review : request.review !== undefined)
    || !Array.isArray(view.entries) || view.entries.length > 32 || (offset && !view.entries.length)
    || (view.nextOffset !== null && (view.nextOffset !== offset + 32 || offset + 32 >= 1024 || view.entries.length !== 32))) {
    return null;
  }
  let last = "";
  for (const row of view.entries) {
    if (!row || Object.keys(row).length !== 2 || !safeName(row.name)
      || (row.kind !== "directory" && row.kind !== "regular-file") || !before(last, row.name)) return null;
    last = row.name;
  }
  return view;
}

export interface DirectoryListing {
  page: DirectoryPage;
  // Keep at most 32 page digests for this view. No prior names or listings
  // belong in the shared store, event log, or a subsequent directory review.
  seen: ReadonlyMap<number, Uint8Array>;
}

// Responses are already checked against the individual request. The same
// review describes one sorted snapshot even when returning to offset zero,
// where the wire protocol requires omitting the cursor.
export async function checkedDirectoryListing(
  prior: DirectoryListing | undefined, response: DirectoryPage, paging: boolean, restrictedEntries?: number | null,
): Promise<DirectoryListing> {
  const page = { ...response, entries: response.entries.map(({ name, kind }) => ({ name, kind })) };
  if (restrictedEntries !== undefined
    && (page.offset !== 0 || page.nextOffset !== null || page.entries.length !== restrictedEntries)) throw new Error();

  const current = prior?.page;
  const same = current && current.path === page.path && current.review === page.review;
  if (paging) {
    if (!current || !same) throw new Error();
    const [left, right] = current.offset < page.offset ? [current, page] : [page, current];
    const last = left.entries.at(-1);
    const first = right.entries[0];
    if (left.nextOffset !== right.offset || !last || !first || !before(last.name, first.name)) throw new Error();
  } else if (page.offset !== 0) throw new Error();

  const data = bytes.encode(JSON.stringify([page.offset, page.nextOffset, page.entries]));
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", data));
  const seen = new Map<number, Uint8Array>(same ? prior?.seen : undefined);
  const earlier = seen.get(page.offset);
  if (earlier && !earlier.every((value, index) => value === digest[index])) throw new Error();
  seen.set(page.offset, digest);
  return { page, seen };
}

export async function readDirectory(request: DirectoryRequest) {
  if (typeof globalThis.crypto?.randomUUID !== "function" || typeof globalThis.crypto?.subtle?.digest !== "function") return null;
  const requestId = "directory-" + crypto.randomUUID();
  const response = await orchestrationRequest("domain.execute", { action: "fs.list", ...request }, requestId);
  // domain.execute sends continuation only inside result.nextOffset.
  if (!singleResult(response, requestId)) return null;
  return parseDirectory(response.result, request);
}
