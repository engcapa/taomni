// Issuer-side integration. The signing implementation stays at the issuer.
// exchange() carries only signed requests and the exact existing page over
// the operator's authenticated channel to the local companion.
import { createHash, randomUUID, verify } from "node:crypto";

const maxLine = 16 * 1024;
const maxStatements = 128 * 1024;
const digest = (bytes) => createHash("sha256").update(bytes).digest("hex");
const validHash = (value) => typeof value === "string" && /^[a-f0-9]{64}$/.test(value);
const token = (value) => typeof value === "string" && /^[A-Za-z0-9_:.-]{1,128}$/.test(value);
const number = (value) => Number.isSafeInteger(value) && value > 0;
const uuid = (value) => typeof value === "string"
  && /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(value);

function requireValid(condition) {
  if (!condition) throw new Error("Invalid signed delivery");
}

function fields(value, names) {
  requireValid(value && typeof value === "object" && !Array.isArray(value)
    && Object.keys(value).length === names.length && names.every((k) => Object.hasOwn(value, k)));
}

function compact(text) {
  requireValid(typeof text === "string");
  const value = JSON.parse(text);
  // Reject ambiguous duplicate keys, alternate numeric encodings and
  // escaped aliases. The relay never rewrites an issuer's signed bytes.
  requireValid(JSON.stringify(value) === text);
  return value;
}

function message(domain, raw) {
  return Buffer.from("taomni.billing." + domain + ".v1\0" + raw, "utf8");
}

function signed(raw, domain, key) {
  requireValid(raw && Buffer.byteLength(raw) <= maxLine && !raw.includes("\r"));
  const envelope = compact(raw);
  fields(envelope, ["payload", "signatureHex"]);
  requireValid(typeof envelope.payload === "string" && typeof envelope.signatureHex === "string"
    && /^[0-9a-fA-F]{128}$/.test(envelope.signatureHex));
  requireValid(verify(null, message(domain, envelope.payload), key, Buffer.from(envelope.signatureHex, "hex")));
  return compact(envelope.payload);
}

function identity(value, first) {
  const ids = ["provider", "issuer", "keyId", "account", "instance", "proofId"];
  fields(value, [...ids, "generation"]);
  requireValid(ids.every((name) => token(value[name])) && number(value.generation)
    && ["codex", "claude-code"].includes(value.provider));
  if (first) {
    requireValid(["provider", "issuer", "keyId", "account"].every((k) => value[k] === first[k]));
  }
}

function inspect(bytes, publicKey) {
  requireValid(publicKey?.type === "public" && publicKey.asymmetricKeyType === "ed25519");
  const text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
  requireValid(text.endsWith("\n"));
  const lines = text.split(/\r?\n/);
  lines.pop();
  const header = signed(lines.shift(), "page", publicKey);
  fields(header, ["identity", "profileGeneration", "sequence", "previousSha256", "issuedAtMs", "statementsSha256"]);
  identity(header.identity);
  requireValid(token(header.profileGeneration) && number(header.sequence) && validHash(header.previousSha256)
    && (header.sequence === 1) === (header.previousSha256 === "0".repeat(64))
    && number(header.issuedAtMs) && header.issuedAtMs <= Date.now()
    && Array.isArray(header.statementsSha256) && lines.length === header.statementsSha256.length
    && lines.length >= 1 && lines.length <= 16);
  let length = 0;
  for (const [index, line] of lines.entries()) {
    length += Buffer.byteLength(line);
    requireValid(length <= maxStatements && digest(line) === header.statementsSha256[index]);
    const bill = signed(line, "final", publicKey);
    identity(bill.identity, header.identity);
    requireValid(bill.profileGeneration === header.profileGeneration
      && number(bill.issuedAtMs) && bill.issuedAtMs <= header.issuedAtMs);
    if (index === 0) {
      requireValid(Object.keys(header.identity).every((key) => bill.identity[key] === header.identity[key]));
    }
  }
  return header;
}

async function authorize(domain, facts, publicKey, sign, signal) {
  signal?.throwIfAborted();
  const payload = JSON.stringify(facts);
  const bytes = message(domain, payload);
  const signature = await sign(Buffer.from(bytes), signal);
  signal?.throwIfAborted();
  requireValid(signature instanceof Uint8Array && signature.length === 64
    && verify(null, bytes, publicKey, signature));
  const line = Buffer.from(JSON.stringify({ payload, signatureHex: Buffer.from(signature).toString("hex") }) + "\n");
  requireValid(line.length <= maxLine + 1);
  return line;
}

/**
 * Run at the signing service for one previously signed page. The callbacks
 * perform the operator's signing and transport. Never retry on an ambiguous
 * reply. Check the original desktop and obtain a new permission first.
 */
export async function deliverSignedPage({ page, publicKey, sign, exchange, signal }) {
  let bytes;
  let outgoing;
  let stage = "page";
  try {
    requireValid(page instanceof Uint8Array && page.byteLength <= maxStatements + maxLine + 34
      && typeof sign === "function" && typeof exchange === "function");
    signal?.throwIfAborted();
    bytes = Buffer.from(page);
    const header = inspect(bytes, publicKey);
    const key = { identity: header.identity, profileGeneration: header.profileGeneration, pageSha256: digest(bytes) };
    const requestId = randomUUID();
    const issuedAtMs = Date.now();
    stage = "pickup signature";
    outgoing = await authorize("pickup", {
      ...key, requestId, sequence: header.sequence, previousSha256: header.previousSha256, issuedAtMs,
    }, publicKey, sign, signal);
    requireValid(Date.now() >= issuedAtMs && Date.now() - issuedAtMs <= 30000);
    stage = "pickup";
    const response = await exchange("billing-pickup", outgoing, signal);
    outgoing.fill(0);
    signal?.throwIfAborted();
    fields(response, ["ok", "status", "requestId", "challenge", "expiresAtMs"]);
    const { challenge, expiresAtMs } = response;
    requireValid(response.ok === true && response.status === "issued" && response.requestId === requestId
      && uuid(challenge) && challenge !== requestId && number(expiresAtMs)
      && expiresAtMs <= issuedAtMs + 300000 && expiresAtMs > Date.now());
    stage = "delivery signature";
    const timestamp = Date.now();
    requireValid(timestamp >= issuedAtMs && timestamp < expiresAtMs);
    const proof = await authorize("delivery", { ...key, challenge, issuedAtMs: timestamp }, publicKey, sign, signal);
    outgoing = Buffer.concat([proof, bytes]);
    proof.fill(0);
    requireValid(Date.now() >= timestamp && Date.now() < expiresAtMs);
    stage = "delivery";
    const receipt = await exchange("billing-deliver", outgoing, signal);
    signal?.throwIfAborted();
    fields(receipt, ["ok", "status", "applied"]);
    requireValid(receipt.ok === true && receipt.status === "received" && receipt.applied === false);
    return { status: "received", applied: false };
  } catch {
    // Even a signer error or malformed JSON can contain private identifiers.
    throw new Error("Issuer handoff failed at " + stage + ". Verify desktop status before any new attempt.");
  } finally {
    bytes?.fill(0);
    outgoing?.fill(0);
  }
}
