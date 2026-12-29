import test from "node:test";
import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, randomUUID, sign, verify } from "node:crypto";
import { resolve } from "node:path";
import { deliverSignedPage } from "./agent-billing-issuer.mjs";
import { createBillingRelay } from "./agent-billing-relay.mjs";

const { publicKey, privateKey } = generateKeyPairSync("ed25519");
const hash = (data) => createHash("sha256").update(data).digest("hex");
const domain = (name, raw) => Buffer.from("taomni.billing." + name + ".v1\0" + raw);
const identity = {
  issuer: "test", keyId: "k1", account: "private-account", provider: "codex",
  instance: "local", generation: 2, proofId: "opaque",
};

function signed(name, body) {
  const payload = JSON.stringify(body);
  return JSON.stringify({ payload, signatureHex: sign(null, domain(name, payload), privateKey).toString("hex") });
}

function page({ end = "\n", changed = {}, bill = {}, rowDomain = "final" } = {}) {
  const row = signed(rowDomain, {
    profileGeneration: "generation-a", identity, receiptId: "private-receipt", issuedAtMs: 100, ...bill,
  });
  const header = signed("page", {
    profileGeneration: "generation-a", identity, issuedAtMs: 120, sequence: 1,
    previousSha256: "0".repeat(64), statementsSha256: [hash(row)], ...changed,
  });
  return Buffer.from(header + end + row + end);
}

function inspect(line, expected) {
  const { payload, signatureHex } = JSON.parse(line);
  assert.ok(verify(null, domain(expected, payload), publicKey, Buffer.from(signatureHex, "hex")));
  return JSON.parse(payload);
}

function setup(input = page()) {
  const challenge = randomUUID();
  const requests = [];
  const buffers = [];
  const args = {
    page: input, publicKey,
    sign: async (bytes) => sign(null, bytes, privateKey),
    exchange: async (cmd, bytes) => {
      requests.push(cmd);
      buffers.push(bytes);
      const end = bytes.indexOf(10);
      const payload = inspect(bytes.subarray(0, end), cmd === "billing-pickup" ? "pickup" : "delivery");
      assert.equal(payload.pageSha256, hash(input));
      assert.equal(payload.profileGeneration, "generation-a");
      assert.deepEqual(payload.identity, identity);
      if (cmd === "billing-pickup") {
        assert.equal(payload.sequence, 1);
        assert.equal(payload.previousSha256, "0".repeat(64));
        assert.equal(end + 1, bytes.length);
        return { ok: true, status: "issued", requestId: payload.requestId, challenge, expiresAtMs: Date.now() + 90000 };
      }
      assert.equal(payload.challenge, challenge);
      assert.deepEqual(bytes.subarray(end + 1), input);
      return { ok: true, status: "received", applied: false };
    },
  };
  return { args, requests, buffers };
}

test("issuer preserves all signed bytes, uses distinct domains and reports receipt only", async () => {
  for (const end of ["\n", "\r\n"]) {
    const { args, requests, buffers } = setup(page({ end }));
    const original = Buffer.from(args.page);
    assert.deepEqual(await deliverSignedPage(args), { status: "received", applied: false });
    assert.deepEqual(requests, ["billing-pickup", "billing-deliver"]);
    assert.deepEqual(args.page, original);
    assert.ok(buffers.every((b) => b.every((v) => !v)));
  }
});

test("invalid or ambiguous inputs cannot reach the signing callback", async () => {
  const valid = page();
  for (const bad of [
    Buffer.alloc(200000), valid.subarray(0, -1), Buffer.concat([valid, Buffer.from("\n")]),
    Buffer.from(valid.toString().replace("private-account", "other")),
    Buffer.from(valid.toString().replace('{"payload":', '{"payload":"ambiguous","payload":')),
    page({ changed: { sequence: 0 } }), page({ changed: { previousSha256: "a".repeat(64) } }),
    page({ changed: { statementsSha256: ["b".repeat(64)] } }), page({ changed: { extra: true } }),
    page({ bill: { identity: { ...identity, proofId: "another" } } }), page({ rowDomain: "page" }),
    page({ bill: { issuedAtMs: 127 } }), page({ bill: { profileGeneration: "other" } }),
  ]) {
    const { args, requests } = setup(bad);
    let signed = false;
    await assert.rejects(deliverSignedPage({ ...args, sign: () => { signed = true; } }), /failed at page/);
    assert.equal(signed, false);
    assert.deepEqual(requests, []);
  }
});

test("a substituted or failing signer never gets a delivery and cannot leak values in errors", async () => {
  const { args, requests } = setup();
  const wrong = generateKeyPairSync("ed25519");
  for (const signRequest of [
    async () => Buffer.alloc(64), async (bytes) => sign(null, bytes, wrong.privateKey),
    async () => { throw new Error("private-account"); },
    async (bytes) => sign(null, bytes.fill(0), privateKey),
  ]) {
    await assert.rejects(deliverSignedPage({ ...args, sign: signRequest }), (e) => {
      assert.doesNotMatch(e.message, /private-account|private-receipt/);
      return e.message.includes("pickup signature");
    });
  }
  assert.deepEqual(requests, []);
});

test("withdrawn, mismatched or expired pickups stop before a second signature", async () => {
  for (const patch of [
    { ok: false }, { status: "applied" }, { requestId: randomUUID() }, { expiresAtMs: 1 },
    { expiresAtMs: Date.now() + 600000 }, { challenge: "wrong" }, { account: "private-account" },
  ]) {
    const { args, requests } = setup();
    let signatures = 0;
    const exchange = async (...input) => ({ ...await args.exchange(...input), ...patch });
    await assert.rejects(deliverSignedPage({
      ...args, sign: (bytes) => { signatures++; return args.sign(bytes); }, exchange,
    }), /failed at pickup\./);
    assert.deepEqual(requests, ["billing-pickup"]);
    assert.equal(signatures, 1);
  }
});

test("the exact page is frozen before signing and withdrawal does not dispatch a new frame", async () => {
  const { args, requests } = setup();
  const cancel = new AbortController();
  const signRequest = async (bytes) => {
    if (requests.length) cancel.abort(new Error("private-account"));
    return args.sign(bytes);
  };
  await assert.rejects(deliverSignedPage({
    ...args, signal: cancel.signal, sign: signRequest,
  }), /failed at delivery signature/);
  assert.deepEqual(requests, ["billing-pickup"]);
  const original = page();
  const second = setup(Buffer.from(original));
  const replace = (bytes) => {
    original.fill(0);
    return second.args.sign(bytes);
  };
  await deliverSignedPage({ ...second.args, page: original, sign: replace });
  assert.deepEqual(second.requests, ["billing-pickup", "billing-deliver"]);
});

test("missing, inconsistent and overbroad final acknowledgements are never automatically retried", async () => {
  for (const patch of [null, { ok: false }, { status: "applied" }, { applied: true }, { extra: "sensitive" }]) {
    const { args, requests } = setup();
    const exchange = async (...input) => {
      const result = await args.exchange(...input);
      if (input[0] === "billing-pickup") return result;
      if (patch === null) throw new Error("private-account");
      return { ...result, ...patch };
    };
    await assert.rejects(deliverSignedPage({ ...args, exchange }), /failed at delivery\. Verify desktop/);
    assert.deepEqual(requests, ["billing-pickup", "billing-deliver"]);
  }
});

test("desktop relay rejects dynamic paths, unpinned programs, excessive input and unrelated commands", async () => {
  const config = {
    cli: resolve(process.platform === "win32" ? "taomni-cli.exe" : "taomni-cli"),
    cliSha256: "a".repeat(64), profile: resolve("disposable"),
  };
  for (const patch of [{ cli: resolve("other") }, { cliSha256: "0".repeat(64) }, { profile: ".." }]) {
    assert.throws(() => createBillingRelay({ ...config, ...patch }), /Unconfirmed/);
  }
  const relay = createBillingRelay(config);
  await assert.rejects(relay("run.approve", Buffer.alloc(1)), /Unconfirmed/);
  await assert.rejects(relay("billing-pickup", Buffer.alloc(20000)), /Unconfirmed/);
  await assert.rejects(relay("billing-deliver", Buffer.alloc(200000)), /Unconfirmed/);
  await assert.rejects(relay("billing-deliver", Buffer.alloc(1), AbortSignal.abort()), /Unconfirmed/);
});
