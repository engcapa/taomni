// Release trust anchors are reviewed with the source. No secrets or provider
// account data belong here. Diagnostics must not echo rejected input.
import { createHash } from "node:crypto";
import { appendFileSync, readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const pricingEnv = "TAOMNI_PRICING_AUTHORITY_JSON";
const billingEnv = "TAOMNI_BILLING_AUTHORITIES_JSON";

// Exact provider IDs accepted by billing_identity::Identity::authority.
// Adapter names, model IDs and PTY programs are never billing identities.
const billingProviders = new Set(["codex", "claude-code", "google-gemini", "deepseek"]);

function requireValid(ok) {
  if (!ok) throw new Error("Invalid orchestration authority configuration");
}

function exact(object, fields) {
  requireValid(object && typeof object === "object" && !Array.isArray(object));
  requireValid(Object.keys(object).length === fields.length &&
    fields.every((key) => Object.hasOwn(object, key)));
}

function token(value) {
  return typeof value === "string" && /^[a-zA-Z0-9_.:-]{1,128}$/.test(value);
}

function authority(pin, counter, extras) {
  exact(pin, ["issuer", "keyId", "publicKeyHex", counter, "revoked", ...extras]);
  requireValid(token(pin.issuer) && token(pin.keyId) && typeof pin.revoked === "boolean");
  requireValid(Number.isSafeInteger(pin[counter]) && pin[counter] > 0);
  requireValid(typeof pin.publicKeyHex === "string" &&
    /^[0-9a-fA-F]{64}$/.test(pin.publicKeyHex) && !/^0+$/.test(pin.publicKeyHex));
}

function pricePin(pricing) {
  authority(pricing, "minimumSequence", ["endpoint"]);
  requireValid(/^[a-zA-Z0-9_-]+$/.test(pricing.issuer));
  const endpoint = pricing.endpoint;
  requireValid(typeof endpoint === "string" && /^[!-~]+$/.test(endpoint) &&
    !/[?#]/.test(endpoint) && URL.canParse(endpoint));
  const url = new URL(endpoint);
  requireValid(url.protocol === "https:" && url.href === endpoint &&
    !url.username && !url.password && url.hostname);
}

function validatePricing(pricing) {
  if (pricing === null) return false;
  requireValid(typeof pricing === "object");
  let issuers;
  let changes;
  if (Object.hasOwn(pricing, "issuers")) {
    exact(pricing, ["issuers", "changes"]);
    ({ issuers, changes } = pricing);
    requireValid(Array.isArray(issuers) && issuers.length >= 3 && issuers.length <= 4 &&
      Array.isArray(changes) && changes.length === issuers.length - 1);
  } else if (Object.hasOwn(pricing, "previous")) {
    exact(pricing, ["previous", "next", "switchAtMs", "previousLastSequence", "nextFirstSequence"]);
    const { previous, next, ...boundary } = pricing;
    issuers = [previous, next];
    changes = [boundary];
  } else {
    issuers = [pricing];
    changes = [];
  }
  issuers.forEach(pricePin);
  requireValid(new Set(issuers.map(pin => pin.issuer)).size === issuers.length &&
    new Set(issuers.map(pin => pin.publicKeyHex.toLowerCase())).size === issuers.length);
  let time = 0;
  let first = 1;
  for (const [i, change] of changes.entries()) {
    exact(change, ["switchAtMs", "previousLastSequence", "nextFirstSequence"]);
    const { switchAtMs, previousLastSequence, nextFirstSequence } = change;
    for (const field of [switchAtMs, previousLastSequence, nextFirstSequence]) {
      requireValid(Number.isSafeInteger(field) && field > 0);
    }
    requireValid(switchAtMs > time && previousLastSequence >= Math.max(first, issuers[i].minimumSequence));
    time = switchAtMs;
    first = nextFirstSequence;
  }
  // A release can raise the next floor to invalidate a transition.
  // Never shift the original boundary to the new minimum.
  return issuers.some(pin => !pin.revoked);
}

export function prepare(raw, env) {
  requireValid(!Object.keys(env).some((key) =>
    [pricingEnv, billingEnv].includes(key.toUpperCase())));
  requireValid(Buffer.byteLength(raw) <= 32768);
  let config;
  try {
    config = JSON.parse(raw);
  } catch {
    requireValid(false);
  }
  // Require unambiguous JSON (including duplicate keys) on every runner.
  requireValid(raw.replaceAll("\r\n", "\n").trim() === JSON.stringify(config, null, 2));
  exact(config, ["pricing", "billing"]);
  const { pricing, billing } = config;
  const pricingActive = validatePricing(pricing);
  requireValid(Array.isArray(billing));
  const keys = new Set();
  for (const pin of billing) {
    const extras = ["provider", "revokedInstances"];
    if (pin && Object.hasOwn(pin, "canGuaranteeRequestCharge")) {
      requireValid(typeof pin.canGuaranteeRequestCharge === "boolean");
      extras.push("canGuaranteeRequestCharge");
    }
    if (pin && Object.hasOwn(pin, "canRequestDelivery")) {
      requireValid(typeof pin.canRequestDelivery === "boolean");
      extras.push("canRequestDelivery");
    }
    authority(pin, "minimumGeneration", extras);
    requireValid(billingProviders.has(pin.provider));
    const instances = pin.revokedInstances;
    requireValid(Array.isArray(instances) && instances.every(token) &&
      new Set(instances).size === instances.length);
    const key = JSON.stringify([pin.provider, pin.issuer, pin.keyId]);
    requireValid(!keys.has(key));
    keys.add(key);
  }
  const digest = createHash("sha256").update(JSON.stringify(config)).digest("hex");
  const lines = [];
  if (pricing) lines.push(pricingEnv + "=" + JSON.stringify(pricing));
  if (billing.length) lines.push(billingEnv + "=" + JSON.stringify(billing));
  return { digest, lines, pricingActive,
    billingActive: billing.filter((pin) => !pin.revoked).length };
}

export function release(raw, mode, env, append = appendFileSync) {
  const { digest, lines, pricingActive, billingActive } = prepare(raw, env);
  requireValid(/^[a-f0-9]{40}$/.test(env.GITHUB_SHA ?? ""));
  const identity = env.GITHUB_SHA + "-" + digest;
  if (mode === "--plan") {
    append(env.GITHUB_OUTPUT, "identity=" + identity + "\n");
  } else {
    requireValid(mode === "--build" && env.EXPECTED_AUTHORITY_IDENTITY === identity);
    if (lines.length) append(env.GITHUB_ENV, lines.join("\n") + "\n");
  }
  console.log(JSON.stringify({ source: env.GITHUB_SHA, digest, pricingActive, billingActive }));
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const file = new URL("../contracts/orchestration-authorities.json", import.meta.url);
  release(readFileSync(file, "utf8"), process.argv[2], process.env);
}
