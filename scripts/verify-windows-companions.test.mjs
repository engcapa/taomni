import { strict as assert } from "node:assert";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { defender, inventory, signer, verifyPayloads, windowsImage } from "./verify-windows-companions.mjs";

const pe = 0x80;
const table = pe + 24 + 240;

function header() {
  const data = Buffer.alloc(1024);
  data.write("MZ");
  data.writeUInt32LE(pe, 0x3c);
  data.write("PE", pe);
  data.writeUInt16LE(0x8664, pe + 4);
  data.writeUInt16LE(2, pe + 6);
  data.writeUInt16LE(240, pe + 20);
  data.writeUInt16LE(0x22, pe + 22);
  data.writeUInt16LE(0x20b, pe + 24);
  data.writeUInt16LE(2, pe + 24 + 68);
  for (const [index, name] of [".text", ".rdata"].entries()) {
    const base = table + index * 40;
    data.write(name, base);
    data.writeUInt32LE(512, base + 16);
    data.writeUInt32LE(1024 + 512 * index, base + 20);
    data.writeUInt32LE(index === 0 ? 0x60000020 : 0x40000040, base + 36);
  }
  return data;
}

function pair() {
  const staged = Object.fromEntries(["taomni", "taomni-cli"].map((name, index) => [
    name, {
      file: name + ".exe", arch: "x86_64", sha256: String(index).repeat(64),
      textSha256: String(index + 2).repeat(64), rdataSha256: String(index + 4).repeat(64),
      signature: "NotSigned", signerSha1: null,
    },
  ]));
  return [staged, {
    nsis: { file: "Taomni-setup.exe", programs: structuredClone(staged) },
    msi: { file: "Taomni.msi", programs: structuredClone(staged) },
  }];
}

test("limits section hashing to bounded 64-bit application file ranges", () => {
  assert.deepEqual(windowsImage(header(), 2048), {
    ".text": { position: 1024, bytes: 512 },
    ".rdata": { position: 1536, bytes: 512 },
  });
  assert.throws(() => windowsImage(header(), 2047));
  assert.throws(() => windowsImage(header().subarray(0, 63), 2048));
  assert.throws(() => windowsImage(header().subarray(0, table + 79), 2048));
});

test("keeps the console and GUI subsystems distinct from installer bootstrappers", () => {
  const cli = header();
  cli.writeUInt16LE(3, pe + 24 + 68);
  windowsImage(cli, 2048, "taomni-cli");
  windowsImage(header(), 2048, "taomni");
  assert.throws(() => windowsImage(cli, 2048, "taomni"), /subsystem/);
  assert.throws(() => windowsImage(header(), 2048, "taomni-cli"), /subsystem/);
});

test("a missing or disabled Defender status cannot be reported as enabled", () => {
  assert.deepEqual(defender(null), { observed: false });
  const sample = { service: true, antivirus: true, realtime: false };
  assert.deepEqual(defender(sample), { observed: true, ...sample });
  assert.throws(() => defender({ ...sample, realtime: "true" }));
  assert.throws(() => defender({}));
});

test("rejects wrong machine, PE32, DLL and corrupted section headers", () => {
  for (const change of [
    (v) => v.write("ZM"), (v) => v.write("xx", pe), (v) => v.writeUInt32LE(0xffffffff, 0x3c),
    (v) => v.writeUInt16LE(0x14c, pe + 4), (v) => v.writeUInt16LE(0xaa64, pe + 4),
    (v) => v.writeUInt16LE(0x10b, pe + 24), (v) => v.writeUInt16LE(0x2022, pe + 22),
    (v) => v.writeUInt16LE(0x20, pe + 22), (v) => v.writeUInt16LE(0, pe + 6),
    (v) => v.writeUInt16LE(97, pe + 6), (v) => v.writeUInt16LE(100, pe + 20),
    (v) => v.writeUInt32LE(0, table + 16), (v) => v.writeUInt32LE(256, table + 20),
    (v) => v.writeUInt32LE(1436, table + 60), (v) => v.writeUInt32LE(0xe0000020, table + 36),
    (v) => v.writeUInt32LE(0x60000040, table + 76), (v) => v.write(".other", table + 40),
    (v) => v.write(".text\0", table + 40),
  ]) {
    const value = header();
    change(value);
    assert.throws(() => windowsImage(value, 2048));
  }
});

test("distinguishes unsigned packages, valid signers and failed verification", () => {
  for (const result of [
    { signature: "NotSigned", signerSha1: null }, { signature: "Valid", signerSha1: "A".repeat(40) },
  ]) assert.deepEqual(signer(result), result);
  for (const signature of ["NotTrusted", "HashMismatch", "UnknownError", "", "NotSigned"]) {
    assert.throws(() => signer({ signature, signerSha1: "A".repeat(40) }));
  }
  assert.throws(() => signer({ signature: "Valid", signerSha1: null }));
  assert.throws(() => signer({ signature: "Valid", signerSha1: "ab".repeat(20) }));
});

test("two equally substituted unsigned companions never establish build identity", () => {
  for (const program of ["taomni", "taomni-cli"]) {
    for (const field of ["textSha256", "rdataSha256", "sha256", "arch", "file"]) {
      const [built, installed] = pair();
      verifyPayloads(built, installed);
      for (const { programs } of Object.values(installed)) programs[program][field] = "f".repeat(64);
      assert.throws(() => verifyPayloads(built, installed));
    }
  }
});

test("a signer can change the file digest only with two identical validated payloads and the staged sections", () => {
  for (const program of ["taomni", "taomni-cli"]) {
    const [built, installed] = pair();
    for (const item of Object.values(installed)) {
      Object.assign(item.programs[program], {
        signature: "Valid", signerSha1: "2".repeat(40), sha256: "e".repeat(64),
      });
    }
    verifyPayloads(built, installed);
    for (const key of ["signerSha1", "sha256", "textSha256", "rdataSha256"]) {
      const next = structuredClone(installed);
      next.msi.programs[program][key] = "8".repeat(key === "signerSha1" ? 40 : 64);
      assert.throws(() => verifyPayloads(built, next));
    }
    Object.assign(built[program], { signature: "Valid", signerSha1: "2".repeat(40) });
    assert.throws(() => verifyPayloads(built, installed));
  }
});

test("both installer kinds and their two members are required", () => {
  const [signed, downgraded] = pair();
  Object.assign(signed.taomni, { signature: "Valid", signerSha1: "F".repeat(40) });
  assert.throws(() => verifyPayloads(signed, downgraded), /signer/);
  for (const format of ["msi", "nsis"]) {
    for (const name of ["taomni", "taomni-cli"]) {
      const [built, installed] = pair();
      delete installed[format].programs[name];
      assert.throws(() => verifyPayloads(built, installed));
      delete installed[format];
      assert.throws(() => verifyPayloads(built, installed));
    }
  }
});

test("rejects a missing or malformed retained identity before reading any files", () => {
  assert.throws(() => inventory({}, "x".repeat(40), "0.6.1", "test"), /identity/);
  assert.throws(() => inventory({}, "a".repeat(40), "../unit", "test"), /identity/);
});

test("invoke the real package gate after both extractions and before disposable cleanup", () => {
  const script = readFileSync(new URL("./verify-windows-release-bundle.ps1", import.meta.url), "utf8");
  const gate = script.indexOf('"verify-windows-companions.mjs"');
  assert(gate > script.indexOf("NSIS and MSI companion CLI payloads differ"));
  assert(gate < script.indexOf("} finally {"));
  for (const value of [
    "Get-MpComputerStatus", "RealTimeProtectionEnabled", "Get-AuthenticodeSignature -LiteralPath", "$siblings.Count -ne 1", "ReparsePoint",
    "taomni-cli-x86_64-pc-windows-msvc.exe", "tauri-artifacts/windows-2022/windows-agent-companion.json",
    "verify-windows-companions.test.mjs", "if ($LASTEXITCODE -ne 0)",
  ]) assert(script.includes(value), value);
});
