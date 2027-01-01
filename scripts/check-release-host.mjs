import { execFileSync } from "node:child_process";
import assert from "node:assert/strict";

const hosts = {
  "ubuntu-22.04": "x86_64-unknown-linux-gnu",
  "ubuntu-22.04-arm": "aarch64-unknown-linux-gnu",
  "windows-2022": "x86_64-pc-windows-msvc",
  "windows-11-arm": "aarch64-pc-windows-msvc",
};
const expected = hosts[process.argv[2]];
assert.ok(expected, "Unknown desktop runner");
const rust = execFileSync("rustc", ["-vV"], { encoding: "utf8" });
assert.equal(rust.match(/^host: (\S+)/m)?.[1], expected, "Wrong release compiler host");
assert.equal(process.env.RUNNER_ARCH, expected.startsWith("aarch64") ? "ARM64" : "X64");
