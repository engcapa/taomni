// Hosted-only integration. The synthetic signer matches the per-instance
// Rust fixture. An isolated test runner represents both sides of the relay.
import { createHash, createPrivateKey, createPublicKey, sign } from "node:crypto";
import { readFileSync, realpathSync } from "node:fs";
import { deliverSignedPage } from "../../../scripts/agent-billing-issuer.mjs";
import { createBillingRelay } from "../../../scripts/agent-billing-relay.mjs";

if (process.env.GITHUB_ACTIONS !== "true" || process.argv.length !== 3) process.exit(2);

try {
  const cli = realpathSync.native(process.env.TAOMNI_QA_CLI);
  const profile = realpathSync.native(process.argv[2]);
  const cliSha256 = createHash("sha256").update(readFileSync(cli)).digest("hex");
  const relay = createBillingRelay({ cli, cliSha256, profile });
  const privateKey = createPrivateKey({
    key: Buffer.concat([Buffer.from("302e020100300506032b657004220420", "hex"), Buffer.alloc(32, 71)]),
    type: "pkcs8", format: "der",
  });
  const page = readFileSync(0);
  const calls = [];
  const receipt = await deliverSignedPage({
    page,
    publicKey: createPublicKey(privateKey),
    sign: async (bytes) => sign(null, bytes, privateKey),
    exchange: async (command, input, signal) => {
      const result = await relay(command, input, signal);
      calls.push(command);
      await relay(command, input, signal).then(
        () => { throw new Error("duplicate accepted"); },
        () => {},
      );
      return result;
    },
  });
  if (calls.join(",") !== "billing-pickup,billing-deliver" || receipt.status !== "received"
    || receipt.applied !== false) process.exit(3);
  process.stdout.write("pickup-and-delivery-received\n");
} catch {
  process.stderr.write("The isolated issuer exchange failed.\n");
  process.exitCode = 1;
}
