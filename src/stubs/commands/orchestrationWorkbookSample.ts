// Public data from the checked-in quarterly.xlsx. These helpers have no
// profile, picker, task, approval, subscription or receipt state.
import type { Cell } from "../../lib/orchestration/localWorkbook";
import { publicArea } from "../../lib/orchestration/publicWorkbook";

export const sample = {
  name: "quarterly.xlsx", bytes: 7115,
  digest: "a90c23459760adafb951109ce2d94fa9bd21ab758d6e86e39f2bed7ca6bbee5f",
  sheets: [{ index: 1, name: "Totals" }, { index: 2, name: "Inventory" }],
};

export function projection(sheet: number, range: string): Cell[] {
  const addresses = publicArea(range)?.addresses;
  if (!addresses || addresses.includes("C2") || sheet === 1 && addresses.includes("C3")) throw new Error();
  const data: Record<string, [Cell["kind"], string]> = sheet === 1
    ? { A1: ["text", "Product"], B1: ["text", "Q4"], C1: ["text", "Q5"], A2: ["text", "Keyboard"],
      B2: ["number", "12"], A3: ["text", "Monitor"], B3: ["number", "8"],
      B35: ["text", "Next page"], M35: ["text", "Beyond L"] }
    : { A1: ["text", "Region"], B1: ["text", "Available"], A2: ["text", "上海"], B2: ["boolean", "true"] };
  if (!addresses.some((address) => data[address])) throw new Error();
  return addresses.map((address) => {
    const [kind, value]: [Cell["kind"], string] = data[address] ?? ["blank", ""];
    return { address, kind, value };
  });
}
