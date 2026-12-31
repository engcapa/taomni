// Browser-only synthetic records. Native QA uses a digest-pinned file
// through the production file broker in the QA app's disposable cache.
import { csvArea, type CsvFile, type CsvRequest, type CsvReview } from "../../lib/orchestration/localCsvRange";
import type { Cell } from "../../lib/orchestration/localWorkbook";

interface Preview {
  subscriptionId: string;
  file: CsvFile;
  choice?: CsvReview;
  phase: "choice" | "review" | "reading" | "ready" | "visible";
  resume?: () => void;
  checks: number;
}

const sessions = new WeakMap<object, Preview>();
const contents: Record<string, string> = {
  A1: "Region", B1: "Plan", C1: "Count", D1: "Flag",
  A2: "North", B2: "Red, blue\nPlum", C2: "07", D2: "",
  A3: "South", B3: 'Say "Hi"', C3: "南方", D3: "OK",
  A4: "West", B4: "Orchard", C4: "43", D4: "Beta",
};

export async function csvRangeFixture(args: Record<string, unknown>, store: { generation: string }) {
  const { kind, context, generation, subscriptionId, command } = args.request as CsvRequest;
  const params = new URLSearchParams(window.location.search);
  if (kind !== "csv" || !subscriptionId || generation !== store.generation
    || params.get("fleetFixture") !== "owner-csv") throw new Error();
  const current = sessions.get(store);
  if (command.type === "clear") {
    if (current?.file.context === context && current.subscriptionId === subscriptionId
      && (!command.review || command.review === current.file.review)) {
      sessions.delete(store);
      current.resume?.();
    }
    return { kind, context, cleared: true };
  }
  if (command.type === "choose") {
    if (params.has("csvCancel")) return { kind, context, cancelled: true };
    const file: CsvFile = {
      kind, context, review: crypto.randomUUID(), expiresAtMs: Date.now() + 120000,
      name: "orchard.csv", digest: "d64a26c93c0365048e5631c33e894af2b919407ffb4d9f92c5fa079ce5d05a7d",
      bytes: 108, layout: { rows: 4, columns: 4, bom: true, endings: "crlf", maxLines: 2 },
    };
    sessions.set(store, { subscriptionId, file, phase: "choice", checks: 0 });
    return file;
  }
  if (!current || current.file.context !== context || current.subscriptionId !== subscriptionId
    || current.file.review !== command.review || Date.now() >= current.file.expiresAtMs) throw new Error();
  const { review, expiresAtMs, layout } = current.file;
  const scope: Pick<CsvFile, "kind" | "context" | "review" | "expiresAtMs"> = { kind, context, review, expiresAtMs };
  if (command.type === "check") {
    if (current.phase === "visible" && params.has("csvRevoke") && current.checks++ > 0) throw new Error();
    return { ...scope, decision: current.choice?.decision ?? null, visible: current.phase === "visible" };
  }
  if (command.type === "reviewCsv") {
    const area = csvArea(command.range, layout);
    if (!area || current.phase !== "choice") throw new Error();
    current.phase = "review";
    current.choice = {
      ...scope, decision: crypto.randomUUID(), layout, width: area.width, height: area.height, range: command.range,
    };
    return current.choice;
  }
  if (!current.choice || current.choice.decision !== command.decision) throw new Error();
  const { decision, range } = current.choice;
  if (command.type === "read" && command.confirmed && command.privateOnly && current.phase === "review") {
    current.phase = "reading";
    if (params.has("holdCsv")) {
      await new Promise<void>((resolve) => {
        const timer = window.setTimeout(resolve, 8000);
        current.resume = () => { window.clearTimeout(timer); resolve(); };
      });
      delete current.resume;
    }
    if (sessions.get(store) !== current || params.has("csvChanged") || Date.now() >= expiresAtMs) throw new Error();
    current.phase = "ready";
    return { ...scope, decision, ready: true };
  }
  if (command.type === "reveal" && current.phase === "ready") {
    current.phase = "visible";
    const area = csvArea(range, layout);
    if (!area || params.has("csvLost")) throw new Error();
    const cells: Cell[] = area.addresses.map((address) => ({
      address, kind: contents[address] === "" ? "blank" : "text", value: contents[address],
    }));
    if (params.has("csvUnsafe")) cells[0].value = "=HYPERLINK()";
    return { ...scope, decision, range, layout, cells };
  }
  throw new Error();
}
