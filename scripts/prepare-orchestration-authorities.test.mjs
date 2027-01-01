import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { prepare, release } from "./prepare-orchestration-authorities.mjs";

const format = (value) => JSON.stringify(value, null, 2);
const empty = { pricing: null, billing: [] };
const common = { issuer: "fixture", keyId: "test.1", publicKeyHex: "ab".repeat(32), revoked: false };
const price = { ...common, endpoint: "https://example.invalid/prices", minimumSequence: 2 };
const issuer = { ...common, provider: "codex", minimumGeneration: 1, revokedInstances: ["old"] };
const active = { pricing: price, billing: [issuer] };
const source = { GITHUB_SHA: "a".repeat(40), GITHUB_OUTPUT: "output", GITHUB_ENV: "env" };

test("disabled anchors stay absent and inherited build pins cannot override the source", () => {
  assert.deepEqual(prepare(format(empty), {}).lines, []);
  for (const key of ["TAOMNI_PRICING_AUTHORITY_JSON", "taomni_billing_authorities_json"]) {
    assert.throws(() => prepare(format(empty), { [key]: "" }));
  }
  const contract = readFileSync(new URL("../contracts/orchestration-authorities.json", import.meta.url), "utf8");
  prepare(contract, {});
});

test("authority build requires plan source and normalized config, including revocations", () => {
  const writes = [];
  const append = (...args) => writes.push(args);
  release(format(active), "--plan", source, append);
  assert.match(writes[0][1], /^identity=a{40}-[0-9a-f]{64}\n$/);
  const env = { ...source, EXPECTED_AUTHORITY_IDENTITY: writes[0][1].trim().split("=")[1] };
  assert.throws(() => release(format(empty), "--build", env, append));
  assert.throws(() => release(format(active), "--build", { ...env, GITHUB_SHA: "b".repeat(40) }, append));
  assert.equal(writes.length, 1);
  release(format(active).replaceAll("\n", "\r\n"), "--build", env, append);
  assert.deepEqual(writes[1], ["env", "TAOMNI_PRICING_AUTHORITY_JSON=" + JSON.stringify(price) +
    "\nTAOMNI_BILLING_AUTHORITIES_JSON=" + JSON.stringify([issuer]) + "\n"]);
  const revoked = prepare(format({ pricing: null, billing: [{ ...issuer, revoked: true }] }), {});
  assert.equal(revoked.billingActive, 0);
  assert.match(revoked.lines[0], /"revoked":true/);
});

test("only canonical endpoints and typed public pins are accepted, diagnostics omit values", () => {
  const invalid = (raw) => assert.throws(() => prepare(raw, {}), {
    message: "Invalid orchestration authority configuration",
  });
  invalid('{"pricing":null,"billing":[],"billing":[]}');
  invalid("bad-private-input");
  invalid(format({ ...empty, account: "bad-private-input" }));
  for (const endpoint of ["http://example.invalid/", "https://user@example.invalid/",
    "https://example.invalid/?", "https://example.invalid/#", "https://EXAMPLE.invalid/path",
    "https://example.invalid/\n", null]) {
    invalid(format({ ...empty, pricing: { ...price, endpoint } }));
  }
  for (const override of [{ minimumSequence: 0 }, { issuer: "." }, { revoked: 1 },
    { publicKeyHex: "0".repeat(64) }, { privateKey: "bad-private-input" }]) {
    invalid(format({ ...empty, pricing: { ...price, ...override } }));
  }
  for (const override of [{ minimumGeneration: -1 }, { provider: "unknown" },
    { keyId: "" }, { revokedInstances: ["x", "x"] }, { revokedInstances: [1] },
    { publicKeyHex: "bad" }, { revokedInstances: [""] }]) {
    invalid(format({ pricing: null, billing: [{ ...issuer, ...override }] }));
  }
  invalid(format({ pricing: null, billing: [issuer, { ...issuer, revoked: true }] }));
});

test("release plan and each desktop builder bind public authorities before signing", () => {
  const yaml = readFileSync(new URL("../.github/workflows/release.yml", import.meta.url), "utf8");
  assert.match(yaml, /authority_identity: .*steps.authorities.outputs.identity/);
  assert.match(yaml, /id: authorities\s+run: node scripts\/prepare-orchestration-authorities.mjs --plan/);
  assert.equal(yaml.match(/EXPECTED_AUTHORITY_IDENTITY: .*needs.plan.outputs.authority_identity.*\s+run: node scripts\/prepare-orchestration-authorities.mjs --build\s+- name: (?:Check updater|Configure fixed macOS)/g)?.length, 2);
});

test("inclusive request charge authority requires an explicit supported billing pin", () => {
  const trusted = { ...issuer, provider: "claude-code", canGuaranteeRequestCharge: true };
  const plan = prepare(format({ pricing: null, billing: [trusted] }), {});
  const ordinary = prepare(format({ pricing: null, billing: [{ ...issuer, provider: "claude-code" }] }), {});
  assert.notEqual(plan.digest, ordinary.digest);
  assert.deepEqual(plan.lines, ["TAOMNI_BILLING_AUTHORITIES_JSON=" + JSON.stringify([trusted])]);
  const codex = { ...issuer, canGuaranteeRequestCharge: true };
  const other = prepare(format({ pricing: null, billing: [codex] }), {});
  assert.notEqual(plan.digest, other.digest);
  assert.deepEqual(other.lines, ["TAOMNI_BILLING_AUTHORITIES_JSON=" + JSON.stringify([codex])]);
  for (const override of [{ canGuaranteeRequestCharge: 1 }, { canGuaranteeRequestCharge: "true" },
    { canGuaranteeRequestCharge: null }, { provider: "acp" }, { requestNanoUsd: "1" }]) {
    assert.throws(() => prepare(format({ pricing: null, billing: [{ ...trusted, ...override }] }), {}));
  }
});

test("Gemini API uses a distinct billing authority without granting general ACP access", () => {
  const pin = { ...issuer, provider: "google-gemini", canGuaranteeRequestCharge: true };
  const plan = prepare(format({ pricing: null, billing: [pin] }), {});
  assert.deepEqual(plan.lines, ["TAOMNI_BILLING_AUTHORITIES_JSON=" + JSON.stringify([pin])]);
  for (const provider of ["gemini", "acp", "acp-v2", "ACP · Gemini"]) {
    assert.throws(() => prepare(format({ pricing: null, billing: [{ ...pin, provider }] }), {}));
  }
});

test("release billing provider names track the desktop account namespace and Core authority rules", () => {
  const sourceText = (file) => readFileSync(new URL("../" + file, import.meta.url), "utf8");
  const desktop = sourceText("src/lib/orchestration/billingProvider.ts");
  const rust = sourceText("src-tauri/src/orchestration/billing_identity.rs");
  const names = JSON.parse(desktop.match(/const providers = (\[[^\]]+\]) as const;/)?.[1] ?? "[]");
  assert.ok(names.length > 0);
  const reviewed = ["claude-code", "codex", "deepseek", "google-gemini"];
  assert.deepEqual(names.toSorted(), reviewed);
  for (const method of ["authority", "can_guarantee_charge"]) {
    const body = rust.split("fn " + method + "(&self)")[1]?.split("\n    }")[0];
    const providerMatch = body?.match(/matches!\(\s*self\.provider\.as_str\(\),\s*([^)]+)\)/);
    assert.ok(providerMatch, "Check Core " + method + " before changing the provider set");
    const providers = providerMatch[1].split("|").map((id) => JSON.parse(id.trim()));
    assert.deepEqual(providers.toSorted(), reviewed);
  }
  for (const provider of names) {
    const pin = { ...issuer, provider, canGuaranteeRequestCharge: true };
    assert.deepEqual(prepare(format({ pricing: null, billing: [pin] }), {}).lines,
      ["TAOMNI_BILLING_AUTHORITIES_JSON=" + JSON.stringify([pin])]);
  }
});

const deepseek = {
  ...issuer, provider: "deepseek", minimumGeneration: 3, canGuaranteeRequestCharge: true,
};

test("DeepSeek API uses the exact Core billing identity and keeps delivery a separate permission", () => {
  const config = (overrides = {}) => format({ pricing: null, billing: [{ ...deepseek, ...overrides }] });
  const plan = prepare(config(), {});
  assert.deepEqual(plan.lines, ["TAOMNI_BILLING_AUTHORITIES_JSON=" + JSON.stringify([deepseek])]);
  assert.equal(plan.billingActive, 1);
  assert.equal(prepare(config({ revoked: true }), {}).billingActive, 0);
  assert.notEqual(plan.digest, prepare(config({ canRequestDelivery: true }), {}).digest);
  assert.notEqual(plan.digest, prepare(config({ canGuaranteeRequestCharge: false }), {}).digest);
  for (const provider of ["DeepSeek API", "DeepSeek CLI", "deepseek-cli", "pty:deepseek", "deepseek-v4-pro",
    "deepseek-coder", "pty:deepseek-coder", "deepseek-flash", "taomni.deepseek.chat.v1", "DeepSeek", "deepseek ", "deepseek\n"]) {
    assert.throws(() => prepare(config({ provider }), {}));
  }
});

test("the four provider identities coexist without sharing a grant, key rotation or revocation", () => {
  const pins = [issuer, { ...issuer, provider: "claude-code", revoked: true },
    { ...issuer, provider: "google-gemini", canRequestDelivery: true }, deepseek];
  const encode = (billing) => format({ pricing: null, billing });
  const plan = prepare(encode(pins), {});
  assert.equal(plan.billingActive, 3);
  assert.deepEqual(plan.lines, ["TAOMNI_BILLING_AUTHORITIES_JSON=" + JSON.stringify(pins)]);
  assert.throws(() => prepare(encode([...pins, { ...deepseek, revoked: true }]), {}));
  const rotated = { ...deepseek, keyId: "new", publicKeyHex: "ce".repeat(32), revokedInstances: ["old", "retired"] };
  const next = prepare(encode([...pins.slice(0, 3), { ...deepseek, revoked: true }, rotated]), {});
  assert.equal(next.billingActive, 3);
  assert.notEqual(next.digest, plan.digest);
});

test("release rejects DeepSeek authority drift before exporting configuration to the builder", () => {
  const config = (override) => format({ pricing: null, billing: [{ ...deepseek, ...override }] });
  const writes = [];
  const append = (...args) => writes.push(args);
  release(config({}), "--plan", source, append);
  const env = { ...source, EXPECTED_AUTHORITY_IDENTITY: writes[0][1].trim().split("=")[1] };
  for (const patch of [{ provider: "codex" }, { minimumGeneration: 4 }, { revoked: true },
    { revokedInstances: [] }, { canRequestDelivery: true }, { canGuaranteeRequestCharge: false }]) {
    assert.throws(() => release(config(patch), "--build", env, append));
  }
  assert.equal(writes.length, 1);
  release(config({}).replaceAll("\n", "\r\n"), "--build", env, append);
  assert.deepEqual(writes[1], ["env", "TAOMNI_BILLING_AUTHORITIES_JSON=" + JSON.stringify([deepseek]) + "\n"]);
});

test("DeepSeek account material is never accepted as release authority data", () => {
  for (const patch of [{ apiKey: "private-example" }, { model: "private-example" },
    { account: "private-example" }, { endpoint: "private-example" }, { instance: "private-example" },
    { canRequestDelivery: "private-example" }, { canGuaranteeRequestCharge: 1 }, { minimumGeneration: 0 }]) {
    assert.throws(() => prepare(format({ pricing: null, billing: [{ ...deepseek, ...patch }] }), {}),
      { message: "Invalid orchestration authority configuration" });
  }
});

test("automatic challenge release requires a separate typed issuer permission", () => {
  const pin = (extra) => format({ pricing: null, billing: [{ ...issuer, ...extra }] });
  const request = prepare(pin({ canRequestDelivery: true }), {});
  const guarantee = prepare(pin({ canGuaranteeRequestCharge: true }), {});
  assert.notEqual(request.digest, guarantee.digest);
  assert.notEqual(request.digest, prepare(pin({ canRequestDelivery: false }), {}).digest);
  assert.notEqual(request.digest, prepare(pin({}), {}).digest);
  assert.match(request.lines[0], /"canRequestDelivery":true/);
  assert.doesNotMatch(request.lines[0], /canGuaranteeRequestCharge/);
  const combined = { canRequestDelivery: true, canGuaranteeRequestCharge: true };
  assert.notEqual(prepare(pin(combined), {}).digest, request.digest);
  for (const value of ["true", 1, 0, null, {}, []]) {
    assert.throws(() => prepare(pin({ canRequestDelivery: value }), {}));
  }
});

// Two separately pinned reference feeds. The sequence counter belongs to
// an issuer and may legitimately restart after the signed handover.
const handover = {
  previous: price, next: { ...price, issuer: "successor", keyId: "second", minimumSequence: 1,
    publicKeyHex: "cd".repeat(32), endpoint: "https://next.example.invalid/prices" },
  switchAtMs: 2345678, previousLastSequence: 18, nextFirstSequence: 1,
};

test("a planned price handover binds both feeds, time and boundary editions to the build", () => {
  const plan = (pricing) => prepare(format({ ...empty, pricing }), {});
  const expected = plan(handover);
  assert.equal(expected.pricingActive, true);
  assert.deepEqual(expected.lines, ["TAOMNI_PRICING_AUTHORITY_JSON=" + JSON.stringify(handover)]);
  const reversed = { previous: handover.next, next: price };
  for (const patch of [reversed, { switchAtMs: handover.switchAtMs + 1 },
    { previousLastSequence: 17 }, { nextFirstSequence: 2 },
    { previous: { ...price, revoked: true } }, { next: { ...handover.next, minimumSequence: 2 } },
    { next: { ...handover.next, endpoint: price.endpoint } }]) {
    const changed = { ...handover, ...patch };
    assert.notEqual(plan(changed).digest, expected.digest);
    assert.throws(() => release(format({ ...empty, pricing: changed }), "--build", {
      ...source, EXPECTED_AUTHORITY_IDENTITY: source.GITHUB_SHA + "-" + expected.digest,
    }, () => assert.fail("must not write a changed pin")), /Invalid orchestration authority/);
  }
  const disabled = plan({ ...handover, previous: { ...price, revoked: true },
    next: { ...handover.next, revoked: true } });
  assert.equal(disabled.pricingActive, false);
  assert.equal(disabled.lines.length, 1);
});

test("ambiguous authority transfers fail before exporting either anchor", () => {
  const invalid = (patch) => assert.throws(() => prepare(format({
    ...empty, pricing: { ...handover, ...patch },
  }), {}), { message: "Invalid orchestration authority configuration" });
  for (const field of ["switchAtMs", "previousLastSequence", "nextFirstSequence"]) {
    for (const bad of [undefined, null, -1, 0, "1", 1.5, Number.MAX_SAFE_INTEGER + 1]) invalid({ [field]: bad });
  }
  for (const field of ["previous", "next"]) {
    for (const bad of [null, [], undefined, { ...handover[field], nested: "private" },
      { ...handover[field], revoked: "no" }, { ...handover[field], endpoint: "http://localhost/" },
      { ...handover[field], keyId: "" }, { ...handover[field], issuer: "non:canonical" }]) {
      invalid({ [field]: bad });
    }
  }
  invalid({ previousLastSequence: 1 });
  invalid({ next: { ...handover.next, issuer: price.issuer } });
  invalid({ next: { ...handover.next, publicKeyHex: price.publicKeyHex.toUpperCase() } });
  invalid({ extra: "unapproved" });
});

function schedule() {
  return {
    issuers: [price, handover.next,
      { ...price, issuer: "third", publicKeyHex: "23".repeat(32) },
      { ...price, issuer: "fourth", publicKeyHex: "45".repeat(32) }],
    changes: [
      { switchAtMs: 100, previousLastSequence: 10, nextFirstSequence: 7 },
      { switchAtMs: 200, previousLastSequence: 7, nextFirstSequence: 12 },
      { switchAtMs: 300, previousLastSequence: 15, nextFirstSequence: 1 },
    ],
  };
}

test("an ordered price schedule preserves every explicit cutover and revocation", () => {
  const config = schedule();
  for (const count of [4, 3]) {
    config.issuers.length = count;
    config.changes.length = count - 1;
    const run = () => prepare(format({ ...empty, pricing: config }), {});
    assert.equal(run().pricingActive, true);
    assert.deepEqual(run().lines, ["TAOMNI_PRICING_AUTHORITY_JSON=" + JSON.stringify(config)]);
    const before = run().digest;
    config.issuers = config.issuers.map(pin => ({ ...pin, revoked: true }));
    assert.equal(run().pricingActive, false);
    assert.notEqual(run().digest, before);
    config.issuers[1].revoked = false;
  }
});

test("a price schedule rejects gaps, reused trust, reversed counters and unapproved data", () => {
  for (const change of [
    s => s.issuers.splice(2),
    s => { s.issuers.push({ ...price, issuer: "fifth", publicKeyHex: "67".repeat(32) });
      s.changes.push({ ...s.changes[2], switchAtMs: 400 }); },
    s => { s.issuers.splice(2); s.changes.splice(1); },
    s => s.changes.splice(0, 1),
    s => { s.issuers[3].issuer = price.issuer; },
    s => { s.issuers[2].publicKeyHex = price.publicKeyHex.toUpperCase(); },
    s => { s.changes[1].switchAtMs = 100; },
    s => { s.changes[2].switchAtMs = 150; },
    s => { s.changes[1].previousLastSequence = 6; },
    s => { s.changes[2].nextFirstSequence = 2.5; },
    s => { s.changes[2].extra = true; },
    s => { s.previous = price; },
    s => { s.issuers[1] = null; },
  ]) {
    const config = JSON.parse(JSON.stringify(schedule()));
    change(config);
    assert.throws(() => prepare(format({ ...empty, pricing: config }), {}),
      { message: "Invalid orchestration authority configuration" });
  }
});
