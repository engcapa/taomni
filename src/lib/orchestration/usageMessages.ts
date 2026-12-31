import { fields } from "./workerOperation";

export type MessagesCoverage = {
  standardTier: number;
  priorityTier: number;
  batchTier: number;
  tierConflicts: number;
  standardSpeed: number;
  fastSpeed: number;
  speedConflicts: number;
  thinkingReports: number;
  thinkingConflicts: number;
};

// Validate each population separately. A Claude record can report a tier
// but no speed or thinking breakdown. Unknown is derived per category.
export function validMessagesCoverage(value: MessagesCoverage, records: number) {
  if (!value || !fields(value, 9) || !Number.isSafeInteger(records) || records <= 0) return false;
  const { standardTier, priorityTier, batchTier, tierConflicts, standardSpeed, fastSpeed,
    speedConflicts, thinkingReports, thinkingConflicts } = value;
  return [standardTier, priorityTier, batchTier, tierConflicts, standardSpeed, fastSpeed, speedConflicts,
    thinkingReports, thinkingConflicts].every((n) => Number.isSafeInteger(n) && n >= 0 && n <= records)
    && standardTier + priorityTier + batchTier + tierConflicts <= records
    && standardSpeed + fastSpeed + speedConflicts <= records
    && thinkingReports + thinkingConflicts <= records;
}
