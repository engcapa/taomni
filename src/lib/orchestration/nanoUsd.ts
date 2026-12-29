export function nanoUsd(input: string) {
  if (!/^\d{1,9}(\.\d{1,9})?$/.test(input)) return "";
  const [whole, decimal = ""] = input.split(".");
  const amount = BigInt(whole + decimal.padEnd(9, "0"));
  return amount > 0n ? amount.toString() : "";
}

export function validNano(value: unknown): value is string {
  return typeof value === "string" && /^(0|[1-9]\d{0,38})$/.test(value) && BigInt(value) < (1n << 128n);
}
