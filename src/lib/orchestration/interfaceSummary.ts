import { inventoryApi, type InventoryReview } from "./ownerInventory";
import { fields } from "./workerOperation";

export const interfaceStates = [
  "up", "down", "lowerLayerDown", "dormant", "testing", "notPresent", "unknown",
] as const;
const keys = ["enabled", "disabled", ...interfaceStates] as const;
export type InterfaceCounts = Record<typeof keys[number], number>;
export type InterfaceReview = InventoryReview<"nettools.interface_summary">;
export type InterfaceProblem = "interfacesUnavailable" | "interfacesChanged" | "interfacesLimit" | "interfacesExpired";

export class InterfaceFailure extends Error {
  readonly problem: InterfaceProblem;
  constructor(problem: InterfaceProblem = "interfacesUnavailable") {
    super(problem);
    this.problem = problem;
  }
}

export function checkedCounts(raw: unknown): InterfaceCounts {
  if (!fields(raw, keys.length)) throw new InterfaceFailure();
  const record = raw as Record<string, unknown>;
  const counts = {} as InterfaceCounts;
  for (const key of keys) {
    const number = record[key];
    if (!Object.hasOwn(record, key) || typeof number !== "number" || !Number.isSafeInteger(number)
      || number < 0 || Object.is(number, -0) || number >= 64) throw new InterfaceFailure();
    counts[key] = number;
  }
  // One loopback is verified separately within the 64-registration cap.
  if (counts.enabled + counts.disabled >= 64
    || interfaceStates.reduce((sum, key) => sum + counts[key], 0) !== counts.enabled) throw new InterfaceFailure();
  return counts;
}

export const interfaces = inventoryApi(
  "nettools.interface_summary",
  checkedCounts,
  (issue) => new InterfaceFailure(`interfaces${issue}`),
);
