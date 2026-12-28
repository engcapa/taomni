export function nanoUsd(input: string) {
  if (!/^\d{1,9}(\.\d{1,9})?$/.test(input)) return "";
  const [whole, decimal = ""] = input.split(".");
  const amount = BigInt(whole + decimal.padEnd(9, "0"));
  return amount > 0n ? amount.toString() : "";
}
