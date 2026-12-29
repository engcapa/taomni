// Desktop-side endpoint for an operator-supplied authenticated transport.
// The caller supplies the installed, trusted CLI and its independent release
// digest at configuration time. Incoming data never chooses a program or path.
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { open, realpath } from "node:fs/promises";
import { basename, isAbsolute, normalize } from "node:path";

function failed() {
  return new Error("Unconfirmed issuer delivery. Check the desktop before retrying.");
}

function requireValid(value) {
  if (!value) throw failed();
}

function checkPath(file) {
  requireValid(typeof file === "string" && isAbsolute(file) && normalize(file) === file
    && !file.includes("\0") && !file.startsWith("\\\\") && !file.startsWith("//"));
}

async function verifyInstallation(file, expected, signal) {
  signal.throwIfAborted();
  requireValid(await realpath(file) === file);
  const child = await open(file, "r");
  try {
    const before = await child.stat({ bigint: true });
    requireValid(before.isFile() && before.size > 0n && before.size <= 512n * 1024n * 1024n
      && (process.platform === "win32" || (before.mode & 0o022n) === 0n));
    const hash = createHash("sha256");
    let count = 0;
    const buffer = Buffer.alloc(64 * 1024);
    for (;;) {
      signal.throwIfAborted();
      const { bytesRead } = await child.read(buffer);
      if (!bytesRead) break;
      count += bytesRead;
      requireValid(BigInt(count) <= before.size);
      hash.update(buffer.subarray(0, bytesRead));
    }
    const after = await child.stat({ bigint: true });
    requireValid(BigInt(count) === before.size && after.size === before.size
      && after.ctimeNs === before.ctimeNs && after.mtimeNs === before.mtimeNs && hash.digest("hex") === expected);
  } finally {
    await child.close();
  }
}

function execute(file, args, bytes, signal) {
  return new Promise((resolve, reject) => {
    const env = process.platform === "win32" ? { SystemRoot: process.env.SystemRoot } : {};
    const cli = spawn(file, args, {
      env, windowsHide: true, shell: false, stdio: ["pipe", "pipe", "ignore"],
      signal, killSignal: "SIGKILL",
    });
    let denied = false;
    let size = 0;
    const output = [];
    const cancel = () => {
      denied = true;
      if (cli.pid && !cli.killed) cli.kill("SIGKILL");
    };
    cli.on("error", cancel);
    cli.stdin.on("error", cancel);
    cli.stdout.on("error", cancel);
    cli.stdout.on("data", (chunk) => {
      size += chunk.length;
      if (size > 2048) return cancel();
      if (!denied) output.push(chunk);
    });
    cli.once("close", (code) => {
      try {
        requireValid(!denied && code === 0 && !signal.aborted);
        const line = Buffer.concat(output).toString("utf8").replace(/\r?\n$/, "");
        requireValid(!line.includes("\n") && !line.includes("\r"));
        const receipt = JSON.parse(line);
        requireValid(JSON.stringify(receipt) === line);
        resolve(receipt);
      } catch {
        reject(failed());
      }
    });
    cli.stdin.end(bytes);
  });
}

/**
 * Call only from an operator-controlled service with an independently
 * authenticated channel to the issuer. Protect the installation directory
 * and profile from replacement. A digest alone cannot protect a mutable path.
 */
export function createBillingRelay({ cli, cliSha256, profile }) {
  checkPath(cli);
  checkPath(profile);
  requireValid(basename(cli) === (process.platform === "win32" ? "taomni-cli.exe" : "taomni-cli")
    && typeof cliSha256 === "string" && /^[0-9a-f]{64}$/.test(cliSha256) && cliSha256 !== "0".repeat(64));
  return async (command, input, signal) => {
    const pickup = command === "billing-pickup";
    requireValid(pickup || command === "billing-deliver");
    const limit = pickup ? 16386 : 16386 + 128 * 1024 + 16384 + 34;
    requireValid(input instanceof Uint8Array && input.length > 0 && input.length <= limit);
    const bytes = Buffer.from(input);
    try {
      const deadline = AbortSignal.timeout(15000);
      const stop = signal ? AbortSignal.any([signal, deadline]) : deadline;
      stop.throwIfAborted();
      requireValid(await realpath(profile) === profile);
      await verifyInstallation(cli, cliSha256, stop);
      stop.throwIfAborted();
      const args = ["orchestration", command, "--profile-dir", profile,
        pickup ? "--pickup-stdin" : "--delivery-stdin", "--json"];
      return await execute(cli, args, bytes, stop);
    } catch {
      throw failed();
    } finally {
      bytes.fill(0);
    }
  };
}
