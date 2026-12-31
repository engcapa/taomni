// Only the explicit browser example. No native paths, user files or office
// renderer are consulted. The native case exercises the checked-in workbook.
import { parseArea, type Cell, type Command, type Owner, type Review, type Workbook } from "../../lib/orchestration/localWorkbook";
import { wordTableFixture } from "./orchestrationWordTable";
import { csvRangeFixture } from "./orchestrationCsvRange";
import { filePairFixture } from "./orchestrationFilePair";

interface Example {
  file: Workbook;
  sub: string;
  review?: Review;
  stage: "choice" | "review" | "pending" | "ready" | "visible";
  resume?: () => void;
  checks: number;
}
const sessions = new WeakMap<object, Example>();

function cells(item: Review) {
  const keys = parseArea(item.range)?.addresses ?? [];
  const table: Record<string, [Cell["kind"], string]> = item.sheet.index === 2
    ? { A1: ["text", "Region"], B1: ["text", "Available"], A2: ["text", "上海"], B2: ["boolean", "true"] }
    : { A1: ["text", "Product"], B1: ["text", "Q4"], C1: ["text", "Q5"],
      A2: ["text", "Keyboard"], B2: ["number", "12"], A3: ["text", "Monitor"], B3: ["number", "8"],
      B35: ["text", "Next page"], M35: ["text", "Beyond L"] };
  if (!keys.some((key) => !!table[key]) || keys.includes("C2") || item.sheet.index === 1 && keys.includes("C3")) throw new Error();
  return keys.map((address) => {
    const [kind, value] = table[address] ?? ["blank", ""];
    return { address, kind, value };
  });
}

export async function workbookFixture(args: Record<string, unknown>, store: { generation: string }) {
  const format = (args.request as { kind?: string }).kind;
  if (format === "wordTable") return wordTableFixture(args, store);
  if (format === "csv") return csvRangeFixture(args, store);
  if (format === "filePair") return filePairFixture(args, store);
  if (format !== undefined && format !== "workbook") throw new Error();
  const query = new URLSearchParams(window.location.search);
  const { context, generation, subscriptionId, command } = args.request as Owner & { command: Command };
  if (generation !== store.generation || !subscriptionId || query.get("fleetFixture") !== "owner-workbook") throw new Error();
  const current = sessions.get(store);
  if (command.type === "clear") {
    if (current?.file.context === context && current.sub === subscriptionId
      && (!command.review || command.review === current.file.review)) {
      sessions.delete(store);
      current.resume?.();
    }
    return { context, cleared: true };
  }
  if (command.type === "choose") {
    if (query.has("bookCancel")) return { context, cancelled: true };
    const file: Workbook = {
      context, review: crypto.randomUUID(), expiresAtMs: Date.now() + 120000,
      name: "quarterly.xlsx", bytes: 7115, digest: "a90c23459760adafb951109ce2d94fa9bd21ab758d6e86e39f2bed7ca6bbee5f",
      sheets: [{ index: 1, name: "Totals" }, { index: 2, name: "Inventory" }],
    };
    sessions.set(store, { file, sub: subscriptionId, stage: "choice", checks: 0 });
    return file;
  }
  if (!current || current.file.context !== context || current.file.review !== command.review || current.sub !== subscriptionId
    || Date.now() >= current.file.expiresAtMs) throw new Error();
  const { review, expiresAtMs } = current.file;
  const bound = { context, review, expiresAtMs };
  if (command.type === "check") {
    if (current.stage === "visible" && query.has("bookRevoke") && current.checks++ > 0) throw new Error();
    return { ...bound, decision: current.review?.decision ?? null, visible: current.stage === "visible" };
  }
  if (command.type === "review" && current.stage === "choice") {
    const area = parseArea(command.range);
    const sheet = current.file.sheets[command.sheet - 1];
    if (!sheet || !area) throw new Error();
    current.review = {
      ...bound, decision: crypto.randomUUID(), width: area.width, height: area.height, sheet, range: command.range,
    };
    current.stage = "review";
    return current.review;
  }
  const target = current.review;
  if (command.type === "review" || !target || target.decision !== command.decision) throw new Error();
  if (command.type === "read" && command.privateOnly && command.confirmed && current.stage === "review") {
    current.stage = "pending";
    if (query.has("holdBook")) {
      await new Promise<void>((resolve) => {
        const timer = window.setTimeout(resolve, 8000);
        current.resume = () => { window.clearTimeout(timer); resolve(); };
      });
      delete current.resume;
    }
    if (sessions.get(store) !== current || query.has("bookChanged")) throw new Error();
    cells(target);
    current.stage = "ready";
    return { ...bound, ready: true, decision: target.decision };
  }
  if (command.type === "reveal" && current.stage === "ready") {
    const result = cells(target);
    if (query.has("bookUnsafe")) result[0].value = "person@example.invalid";
    current.stage = "visible";
    return { ...bound, decision: target.decision, sheet: target.sheet, range: target.range, cells: result };
  }
  throw new Error();
}
