// Browser fixture only. Native QA uses a separate, digest-pinned DOCX.
import { wordArea, type DocumentTables, type TableReview, type WordTableRequest } from "../../lib/orchestration/localWordTable";
import type { Cell } from "../../lib/orchestration/localWorkbook";

interface State {
  file: DocumentTables;
  subscription: string;
  stage: "selection" | "review" | "reading" | "ready" | "visible";
  choice?: TableReview;
  resume?: () => void;
  checks: number;
}
const active = new WeakMap<object, State>();

export async function wordTableFixture(args: Record<string, unknown>, store: { generation: string }) {
  const { context, kind, command, generation, subscriptionId } = args.request as WordTableRequest;
  const query = new URLSearchParams(window.location.search);
  if (kind !== "wordTable" || !subscriptionId || generation !== store.generation
    || query.get("fleetFixture") !== "owner-word-table") throw new Error();
  const current = active.get(store);
  if (command.type === "clear") {
    if (current?.file.context === context && current.subscription === subscriptionId
      && (!command.review || current.file.review === command.review)) {
      active.delete(store);
      current.resume?.();
    }
    return { context, kind, cleared: true };
  }
  if (command.type === "choose") {
    if (query.has("wordCancel")) return { context, kind, cancelled: true };
    const file: DocumentTables = {
      context, kind, review: crypto.randomUUID(), expiresAtMs: Date.now() + 120000,
      name: "planning-notes.docx", digest: "35c10a4762e536a56fb0c6d031b28ab7a9698b24faaea65600bb83c0b622fef8",
      bytes: 37997, tables: [{ index: 1, rows: 2, columns: 2 }],
    };
    active.set(store, { file, subscription: subscriptionId, stage: "selection", checks: 0 });
    return file;
  }
  if (!current || current.file.context !== context || current.subscription !== subscriptionId
    || current.file.review !== command.review || Date.now() >= current.file.expiresAtMs) throw new Error();
  const { review, expiresAtMs } = current.file;
  const bound = { kind, context, review, expiresAtMs };
  if (command.type === "check") {
    if (current.stage === "visible" && query.has("wordRevoke") && current.checks++ > 0) throw new Error();
    return { ...bound, decision: current.choice?.decision ?? null, visible: current.stage === "visible" };
  }
  if (command.type === "reviewTable") {
    const table = current.file.tables[command.table - 1];
    const area = wordArea(command.range, table);
    if (current.stage !== "selection" || !table || !area) throw new Error();
    current.choice = {
      ...bound, decision: crypto.randomUUID(), table, width: area.width, height: area.height, range: command.range,
    };
    current.stage = "review";
    return current.choice;
  }
  const choice = current.choice;
  if (!choice || choice.decision !== command.decision) throw new Error();
  const { decision, table, range } = choice;
  if (command.type === "read" && command.privateOnly && command.confirmed && current.stage === "review") {
    current.stage = "reading";
    if (query.has("holdWord")) {
      await new Promise<void>((resolve) => {
        const timer = window.setTimeout(resolve, 8000);
        current.resume = () => { window.clearTimeout(timer); resolve(); };
      });
      delete current.resume;
    }
    if (query.has("wordChanged") || active.get(store) !== current) throw new Error();
    current.stage = "ready";
    return { ...bound, decision, ready: true };
  }
  if (command.type === "reveal" && current.stage === "ready") {
    current.stage = "visible";
    if (query.has("wordLost")) throw new Error();
    const values: Record<string, string> = { A1: "Task", B1: "Status", A2: "Pilot", B2: "Ready" };
    const cells: Cell[] = (wordArea(range, table)?.addresses ?? []).map((address) => ({
      address, kind: "text", value: query.has("wordUnsafe") ? "<img src=x>" : values[address],
    }));
    return { ...bound, decision, table, range, cells };
  }
  throw new Error();
}
