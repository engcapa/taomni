import { describe, expect, it } from "vitest";
import { pricingParams, pricingResult, type PricingRoute } from "./pricingRoute";

const proxyUrl = "socks5://127.0.0.1:1080";
const endpointUrl = "https://prices.example.invalid/price.json";
const reply = { proxyMode: "direct", directMode: true, pricingVersion: "table", modelCount: 3,
  remoteFetched: true, preservedTrustedTable: false };

describe("pricing route compatibility", () => {
  it("distinguishes a saved retry, an omitted endpoint and an explicit clear", () => {
    expect(pricingParams()).toEqual({});
    expect(pricingParams({ directMode: true })).toEqual({ proxyMode: "direct", directMode: true });
    expect(pricingParams({ proxyMode: "custom", proxyUrl })).toEqual({ proxyMode: "custom", directMode: false, proxyUrl });
    expect(pricingParams({ endpointUrl })).toEqual({ proxyMode: "settings", directMode: false, endpointUrl });
    expect(pricingParams({ proxyMode: "settings", endpointUrl: " " })).toEqual({
      proxyMode: "settings", directMode: false, endpointUrl: null,
    });
  });

  it("checks the requested mode without guessing the saved endpoint", () => {
    for (const remoteFetched of [true, false]) {
      expect(pricingResult({ ...reply, remoteFetched }, { proxyMode: "direct" })).toBe(true);
      expect(pricingResult({ ...reply, remoteFetched }, { proxyMode: "settings" })).toBe(false);
      expect(pricingResult({ ...reply, remoteFetched }, {})).toBe(true);
    }
    expect(pricingResult(reply, { proxyMode: "direct", endpointUrl: null })).toBe(false);
    expect(pricingResult(reply, { proxyMode: "direct", endpointUrl })).toBe(true);
  });

  it.each([
    { proxyMode: "direct", directMode: false, endpointUrl },
    { proxyMode: "custom", directMode: true, proxyUrl, endpointUrl },
    { proxyMode: "settings", proxyUrl, endpointUrl },
    { proxyMode: "settings", endpointUrl: "https://prices.example.invalid/" + "例".repeat(700) },
    { proxyMode: "settings", endpointUrl: "https://prices.example.invalid/?a" },
    { proxyMode: "direct", endpointUrl: "", directMode: 0 },
    { proxyMode: "custom", proxyUrl: "", endpointUrl },
  ])("rejects ambiguous or invalid input %j before invoking Core", (route) => {
    expect(pricingParams(route as PricingRoute)).toBeNull();
  });
});
