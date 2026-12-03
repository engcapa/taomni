/** The host snapshots the opening preference for each document. Codecs also
 * enforce this absolute ceiling when running in a worker or a standalone module. */
export const DEFAULT_OFFICE_OPEN_MIB = 128;
export const MAX_OFFICE_OPEN_MIB = 512;
export const MAX_OFFICE_BYTES = MAX_OFFICE_OPEN_MIB * 1024 * 1024;

export function validOfficeOpenMiB(value: unknown): value is number {
  return typeof value === "number" && Number.isInteger(value) && value >= 1 && value <= MAX_OFFICE_OPEN_MIB;
}
