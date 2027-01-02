import type { RaceComparison } from "./raceComparison";
import type { RaceFile } from "./raceFiles";
import { fields } from "./workerOperation";

export type RaceCandidate = {
  reference: string;
  parent: string;
  tree: string;
  object: string;
  timestamp: number;
  author: string;
  subject: string;
};

export function sameFiles(files: RaceFile[], prior: RaceFile[]) {
  return files.length === prior.length && files.every(({ path, before, after }, i) =>
    path === prior[i].path && before === prior[i].before && after === prior[i].after);
}

export async function checkedCandidate(raw: unknown, target: RaceComparison): Promise<RaceCandidate> {
  const fail = () => new Error("unverified");
  if (!fields(raw, 7)) throw fail();
  const { reference, parent, tree, object, timestamp, author, subject } = raw as RaceCandidate;
  const valid = (oid: string) => typeof oid === "string" && /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(oid) && !/^0+$/.test(oid);
  if (!valid(parent) || !valid(tree) || !valid(object) || parent.length !== tree.length || parent.length !== object.length
    || parent === tree || !Number.isSafeInteger(timestamp) || timestamp <= 0 || timestamp > 253_402_300_799
    || author !== "Taomni review <candidate@taomni.invalid>" || subject !== "Review saved race winner"
    || ![target.taskId, target.dispatchId].every((id) => /^[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}$/.test(id)
      && !id.includes("..") && !/(?:\.|\.lock)$/i.test(id))
    || reference !== "refs/taomni/candidates/" + target.taskId + "/" + target.dispatchId) throw fail();

  // All fields are fixed ASCII. The Git object ID identifies the proposed
  // bytes only. Neither this digest nor the preview authorizes publication.
  const who = author + " " + timestamp + " +0000";
  const body = "tree " + tree + "\nparent " + parent + "\nauthor " + who + "\ncommitter " + who + "\n\n" + subject + "\n";
  const input = new TextEncoder().encode("commit " + body.length + "\0" + body);
  const bytes = await crypto.subtle.digest(parent.length === 40 ? "SHA-1" : "SHA-256", input);
  const computed = Array.from(new Uint8Array(bytes), (b) => b.toString(16).padStart(2, "0")).join("");
  if (computed !== object) throw fail();
  return { reference, parent, tree, object, timestamp, author, subject };
}
