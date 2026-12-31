// Read the files extracted by the Windows release job. Never launch them.
import { createHash } from "node:crypto";
import { closeSync, fstatSync, lstatSync, mkdirSync, openSync, readFileSync, readSync, writeFileSync } from "node:fs";
import { basename, dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const names = { taomni: "taomni.exe", "taomni-cli": "taomni-cli.exe" };
const formats = ["nsis", "msi"];
const hex = /^[a-f0-9]{64}$/;
const sha = (body) => createHash("sha256").update(body).digest("hex");

export function windowsImage(header, size, program) {
  if (header.length < 64 || header.readUInt16LE(0) !== 0x5a4d) throw new Error("Not an MZ executable");
  const offset = header.readUInt32LE(0x3c);
  if (offset < 64 || offset + 24 > header.length || header.readUInt32LE(offset) !== 0x4550) {
    throw new Error("Invalid PE header offset or signature");
  }
  const machine = header.readUInt16LE(offset + 4);
  const flags = header.readUInt16LE(offset + 22);
  const length = header.readUInt16LE(offset + 20);
  const count = header.readUInt16LE(offset + 6);
  const start = offset + 24 + length;
  const end = start + count * 40;
  if (machine !== 0x8664 || (flags & 0x2002) !== 2 || !count || count > 96
    || length < 112 || end > header.length || end > size
    || header.readUInt16LE(offset + 24) !== 0x20b) {
    throw new Error("Expected a Windows x86-64 PE32+ executable");
  }
  // The desktop must be a GUI application. A redirected CLI must attach
  // to the console rather than relying on an extra desktop window.
  const subsystem = header.readUInt16LE(offset + 24 + 68);
  if (subsystem !== (program === "taomni-cli" ? 3 : 2)) {
    throw new Error("Wrong Windows console or GUI subsystem");
  }
  const sections = {};
  const ranges = [];
  for (let i = start; i < end; i += 40) {
    const name = header.subarray(i, i + 8).toString("latin1").replace(/\0+$/, "");
    const bytes = header.readUInt32LE(i + 16);
    const position = header.readUInt32LE(i + 20);
    if (bytes) {
      if (position < end || position + bytes > size
        || ranges.some(([a, b]) => a < position + bytes && position < b)) {
        throw new Error("Invalid or overlapping PE section");
      }
      ranges.push([position, position + bytes]);
    }
    if (![".text", ".rdata"].includes(name)) continue;
    const attrs = header.readUInt32LE(i + 36);
    const expected = name === ".text" ? 0x60000000 : 0x40000000;
    if (sections[name] || !bytes || (attrs & 0xe0000000) !== expected) {
      throw new Error("Repeated, empty or wrongly protected PE section");
    }
    sections[name] = { position, bytes };
  }
  if (!sections[".text"] || !sections[".rdata"]) throw new Error("Missing required PE sections");
  return sections;
}

export function signer({ signature, signerSha1 }) {
  if (signature === "NotSigned" && signerSha1 === null) return { signature, signerSha1: null };
  if (signature !== "Valid" || typeof signerSha1 !== "string" || !/^[A-F0-9]{40}$/.test(signerSha1)) {
    throw new Error("Indeterminate or invalid Windows Authenticode result");
  }
  return { signature, signerSha1 };
}

function chunk(fd, offset, count) {
  const buffer = Buffer.alloc(count);
  let total = 0;
  while (total < count) {
    const received = readSync(fd, buffer, total, count - total, offset + total);
    if (!received) throw new Error("Unexpected end of release input");
    total += received;
  }
  return buffer;
}

function sum(fd, { position = 0, bytes }) {
  const hash = createHash("sha256");
  for (let start = 0; start < bytes; start += 1024 * 1024) {
    hash.update(chunk(fd, position + start, Math.min(bytes - start, 1024 * 1024)));
  }
  return hash.digest("hex");
}

function observe(input, kind, staged = false) {
  const { path, sha256 } = input;
  const before = lstatSync(path, { bigint: true });
  const limit = kind === "taomni-cli" ? 256 : 512;
  if (!before.isFile() || (!staged && before.nlink !== 1n)
    || before.size < 1n || before.size > BigInt(limit * 1024 * 1024)) {
    throw new Error("Expected a unique, bounded regular Windows payload");
  }
  const same = (v) => v.dev === before.dev && v.ino === before.ino
    && v.size === before.size && v.ctimeNs === before.ctimeNs;
  const fd = openSync(path, "r");
  try {
    const bytes = Number(before.size);
    if (!same(fstatSync(fd, { bigint: true })) || !hex.test(sha256) || sum(fd, { bytes }) !== sha256) {
      throw new Error("File does not match the original Windows observation");
    }
    const record = { file: basename(path), bytes, sha256, ...signer(input) };
    // NSIS bootstrapper architecture can differ from its x64 payload.
    if (Object.hasOwn(names, kind)) {
      const ranges = windowsImage(chunk(fd, 0, Math.min(bytes, 65536)), bytes, kind);
      record.subsystem = kind === "taomni-cli" ? "console" : "gui";
      record.arch = "x86_64";
      record.textSha256 = sum(fd, ranges[".text"]);
      record.rdataSha256 = sum(fd, ranges[".rdata"]);
    }
    if (!same(fstatSync(fd, { bigint: true })) || !same(lstatSync(path, { bigint: true }))) {
      throw new Error("Windows release input changed during inspection");
    }
    return record;
  } finally {
    closeSync(fd);
  }
}

export function verifyPayloads(staged, packages) {
  for (const format of formats) {
    const item = packages[format];
    if (!item || !item.file?.toLowerCase().endsWith(format === "nsis" ? "-setup.exe" : ".msi")) {
      throw new Error("Expected one NSIS and one MSI installer");
    }
    for (const [key, file] of Object.entries(names)) {
      const built = staged[key];
      const installed = item.programs?.[key];
      const paired = packages.nsis.programs?.[key];
      if (!installed || !built || installed.file.toLowerCase() !== file || installed.arch !== "x86_64"
        || built.arch !== installed.arch || !hex.test(installed.sha256)
        || paired?.sha256 !== installed.sha256 || paired?.signature !== installed.signature
        || paired?.signerSha1 !== installed.signerSha1) {
        throw new Error("Windows installers must carry the same Core and CLI");
      }
      for (const field of ["textSha256", "rdataSha256"]) {
        if (!hex.test(built[field]) || installed[field] !== built[field]) {
          throw new Error("Windows executable sections do not match the staged build");
        }
      }
      signer(installed);
      signer(built);
      if (built.signature === "Valid" && (installed.signature !== "Valid" || installed.signerSha1 !== built.signerSha1)) {
        throw new Error("A signed Windows executable must retain its staged signer");
      }
      if ((installed.signature !== "Valid" || built.signature === "Valid")
          && installed.sha256 !== built.sha256) {
        throw new Error("Windows executable bytes differ from the staged build");
      }
    }
  }
}

export function defender(status) {
  if (status === null) return { observed: false };
  const { service, antivirus, realtime } = status;
  if (![service, antivirus, realtime].every((v) => typeof v === "boolean")) {
    throw new Error("Incomplete Defender observation");
  }
  return { observed: true, service, antivirus, realtime };
}

export function inventory(input, sourceSha, version, runner) {
  if ((sourceSha !== null && !/^[0-9a-f]{40}$/.test(sourceSha))
    || !/^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.+-]+)?$/.test(version)) {
    throw new Error("Invalid Windows release identity");
  }
  const programs = (files, staged) => Object.fromEntries(Object.keys(names)
    .map((key) => [key, observe(files[key], key, staged)]));
  const staged = programs(input.staged, true);
  const packages = {};
  for (const format of formats) {
    const { installer, payload } = input[format];
    if (dirname(resolve(payload.taomni.path)).toLowerCase() !== dirname(resolve(payload["taomni-cli"].path)).toLowerCase()) {
      throw new Error("The companion must be adjacent to the desktop executable");
    }
    packages[format] = { ...observe(installer, format), programs: programs(payload, false) };
  }
  verifyPayloads(staged, packages);
  return {
    schema: "taomni.windows.companion.v1", sourceSha, coreVersion: version,
    runnerImage: runner, defender: defender(input.defender), target: "x86_64-pc-windows-msvc", staged, packages,
  };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [source, output] = process.argv.slice(2);
  const manifest = JSON.parse(readFileSync(new URL("../package.json", import.meta.url), "utf8"));
  const config = JSON.parse(process.env.TAURI_RELEASE_CONFIG || "{}");
  if (output && !process.env.GITHUB_SHA) throw new Error("Retained evidence requires a source commit");
  const record = inventory(
    JSON.parse(readFileSync(source, "utf8")), process.env.GITHUB_SHA ?? null, config.version ?? manifest.version,
    process.env.ImageVersion ?? null,
  );
  const body = JSON.stringify(record, null, 2) + "\n";
  process.stdout.write(body);
  if (output) {
    mkdirSync(dirname(output), { recursive: true });
    writeFileSync(output, body, { flag: "wx" });
    console.log("Windows companion inventory SHA256", sha(body));
  }
}
