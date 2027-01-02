import type { RaceChanges } from "./raceComparison";
import { fields } from "./workerOperation";

export type RaceFile = { path: string; before: string | null; after: string | null };

export function fitsFileReview(counts: RaceChanges) {
  const total = counts.added + counts.deleted + counts.modified;
  return total >= 1 && total <= 8 && !counts.modeOnly && !counts.special && !counts.typeChanged;
}

function sourcePath(value: string) {
  if (typeof value !== "string" || value.length > 240 || !/\.(rs|tsx?|jsx?|go|java|c|h|cpp|hpp|py|md|txt)$/.test(value)) return false;
  const parts = value.split("/");
  return parts.length <= 16 && parts.every((name) => /^[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}$/.test(name)
    && !name.includes("..") && !/(?:\.|\.lock)$/i.test(name)
    && !/^(?:con|nul|prn|aux|com[0-9]|lpt[0-9])(?:\.|$)/i.test(name)
    && !/^(?:node_modules|vendor|dist|target|build\.rs|credentials|secrets\.json|passwd|shadow|id_rsa|id_ed25519|id_ecdsa|netrc|kubeconfig|authorized_keys|credentials\.json)$/i.test(name)
    && !/\.(pem|p12|pfx|key|jks|kdbx|env|keystore)$/i.test(name));
}

export function checkedFiles(value: unknown, counts: RaceChanges): RaceFile[] {
  const fail = () => new Error("unverified");
  if (!fitsFileReview(counts) || !Array.isArray(value) || value.length !== counts.added + counts.deleted + counts.modified) throw fail();
  // The input grammar is ASCII. Only identically spelled directories can
  // recur in a group. A null value reserves the whole path for a file.
  const paths = new Map<string, string | null>();
  const encoder = new TextEncoder();
  let remaining = 128 * 1024;
  function text(raw: unknown) {
    if (raw === null) return null;
    if (typeof raw !== "string" || raw.length > 32768
      || /[\u061c\u200b-\u200f\u2028-\u202e\u2060\u2066-\u2069\ufeff\ud800-\udfff]|\r(?!\n)/u.test(raw)
      || [...raw].some((c) => (/\p{Cc}/u.test(c) && !["\n", "\r", "\t"].includes(c)))) throw fail();
    const length = encoder.encode(raw).length;
    remaining -= length;
    if (length > 32768 || remaining < 0) throw fail();
    return raw;
  }
  const expected = { ...counts };
  const files: RaceFile[] = [];
  for (const row of value) {
    if (!fields(row, 3) || !sourcePath(row.path) || paths.has(row.path.toLowerCase())) throw fail();
    for (let slash = row.path.indexOf("/"); slash >= 0; slash = row.path.indexOf("/", slash + 1)) {
      const directory = row.path.slice(0, slash);
      const key = directory.toLowerCase();
      if (paths.has(key) && paths.get(key) !== directory) throw fail();
      paths.set(key, directory);
    }
    paths.set(row.path.toLowerCase(), null);
    const before = text(row.before);
    const after = text(row.after);
    if (before === after) throw fail();
    const kind = before === null ? "added" : after === null ? "deleted" : "modified";
    if (--expected[kind] < 0) throw fail();
    files.push({ path: row.path, before, after });
  }
  return files;
}
