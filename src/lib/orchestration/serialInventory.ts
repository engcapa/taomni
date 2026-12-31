// Only the original main window can review a Linux registration snapshot.
// Do not turn this private capability into a Worker action or a port picker.
import { inventoryApi, type InventoryOwner, type InventoryReview } from "./ownerInventory";

export type SerialOwner = InventoryOwner;
export type SerialReview = InventoryReview<"serial.list">;
export type SerialProblem = "serialUnavailable" | "serialChanged" | "serialLimit" | "serialExpired";

export class SerialFailure extends Error {
  readonly problem: SerialProblem;
  constructor(problem: SerialProblem = "serialUnavailable") {
    super(problem);
    this.problem = problem;
  }
}

export function validRegistrations(value: unknown): value is string[] {
  if (!Array.isArray(value) || value.length > 32) return false;
  let previous = -1;
  for (const name of value) {
    if (typeof name !== "string" || name.length > 10) return false;
    const match = /^tty(ACM|USB)(0|[1-9][0-9]{0,3})$/.exec(name);
    if (!match || Number(match[2]) > 4095) return false;
    const rank = (match[1] === "USB" ? 4096 : 0) + Number(match[2]);
    if (rank <= previous) return false;
    previous = rank;
  }
  return true;
}

const api = inventoryApi("serial.list", (value) => {
  if (!validRegistrations(value)) throw new SerialFailure();
  return [...value];
}, (issue) => new SerialFailure(`serial${issue}`));

export const reviewSerial = api.review;
export const listSerial = api.disclose;
export const compareSerial = api.compare;
export const cancelSerial = api.cancel;
