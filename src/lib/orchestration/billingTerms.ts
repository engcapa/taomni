export const billingCurrency = (value: unknown): value is string => typeof value === "string"
  && /^(USD|EUR|GBP|CNY|JPY|AUD|CAD|CHF|HKD|INR|KRW|SGD|TWD|BRL|MXN|NZD|SEK|NOK|DKK)$/.test(value);
export const billingIdentifier = (value: unknown): value is string => typeof value === "string"
  && /^[a-zA-Z0-9._:-]{1,128}$/.test(value);
