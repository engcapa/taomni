// Checked against Core's supported statement and entitlement currencies by
// check-orchestration-contracts. This list has no authority to set a rate.
const currencies = new Set([
  "USD", "EUR", "GBP", "CNY", "JPY", "AUD", "CAD", "CHF", "HKD", "INR",
  "KRW", "SGD", "TWD", "BRL", "MXN", "NZD", "SEK", "NOK", "DKK",
]);

export const billingCurrency = (value: unknown): value is string => typeof value === "string" && currencies.has(value);
export const billingIdentifier = (value: unknown): value is string => typeof value === "string"
  && /^[a-zA-Z0-9._:-]{1,128}$/.test(value);
