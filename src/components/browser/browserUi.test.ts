import { describe, expect, it } from "vitest";
import type { TranslateFn } from "../../lib/i18n";
import { findSummary } from "./browserUi";

const translate: TranslateFn = (key, args) =>
  key === "browser.findResults" ? `${args?.current}/${args?.total}` : key;

describe("browser find summary", () => {
  const result = { tabId: "a", navId: 2, query: "needle", matches: -1, current: 1, failed: false };

  it("distinguishes WebKit's match signal from an exact count", () => {
    expect(findSummary(result, translate)).toBe("browser.findMatchFound");
    expect(findSummary({ ...result, matches: 3 }, translate)).toBe("1/3");
  });

  it("preserves no-match and failure feedback", () => {
    expect(findSummary({ ...result, matches: 0, current: 0 }, translate)).toBe("browser.findNoResults");
    expect(findSummary({ ...result, failed: true }, translate)).toBe("browser.findFailed");
  });
});
