#!/usr/bin/env node
/**
 * Orchestration v1 contract drift check (§3.2 / TASK-04).
 * Verifies that `contracts/orchestration.v1.schema.json`, `schema_export.rs::COMMANDS`,
 * `taomni-cli/src/main.rs`, and `src/lib/orchestration/ipc.ts` stay strictly synchronized.
 */
import { cliContractErrors } from "./orchestration-cli-contract.mjs";
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const read = (rel) => fs.readFileSync(path.join(root, rel), "utf8");

const schema = JSON.parse(read("contracts/orchestration.v1.schema.json"));
const capSchema = JSON.parse(read("contracts/capability.v1.schema.json"));
const schemaCommands = schema?.properties?.command?.enum ?? [];

const rustExport = read("src-tauri/src/orchestration/schema_export.rs");
const commandsBlock = rustExport.match(/pub const COMMANDS:\s*&\[&str\]\s*=\s*&\[([\s\S]*?)\];/);
if (!commandsBlock) {
  console.error("Failed to parse COMMANDS from schema_export.rs");
  process.exit(1);
}
const rustCommands = [...commandsBlock[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);

const errors = [];
if (schema.protocol !== "taomni.orchestration.contract.v1") {
  errors.push(`Unexpected orchestration protocol in schema: ${schema.protocol}`);
}
if (capSchema.protocol !== "taomni.capability.contract.v1") {
  errors.push(`Unexpected capability protocol in schema: ${capSchema.protocol}`);
}
if (JSON.stringify(schemaCommands) !== JSON.stringify(rustCommands)) {
  errors.push(
    `Command list drift between contracts/orchestration.v1.schema.json (${schemaCommands.length}) and schema_export.rs (${rustCommands.length})`,
  );
}

const ipcTs = read("src/lib/orchestration/ipc.ts");
if (!ipcTs.includes('"taomni.orchestration.contract.v1"')) {
  errors.push("src/lib/orchestration/ipc.ts does not declare taomni.orchestration.contract.v1");
}
const cliRs = ["main.rs", "delegate_stdio.rs", "document_undo.rs"]
  .map((name) => read(`src-tauri/crates/taomni-cli/src/${name}`)).join("\n");
for (const manifest of ["src-tauri/Cargo.toml", "src-tauri/crates/taomni-cli/Cargo.toml"]) {
  const version = read(manifest).match(/^version\s*=\s*"([^"]+)"/m)?.[1];
  if (version !== JSON.parse(read("package.json")).version) errors.push(`Mismatched Core/CLI version in ${manifest}`);
}
if (!cliRs.includes('"taomni.orchestration.contract.v1"')) {
  errors.push("src-tauri/crates/taomni-cli/src/main.rs does not declare taomni.orchestration.contract.v1");
}

// Verify every command emitted by taomni-cli exists in the authoritative contract enum.
errors.push(...cliContractErrors(cliRs, schemaCommands, [
  read("src-tauri/src/orchestration/live_reads.rs"),
  read("src-tauri/src/orchestration/domain_dispatch.rs"),
  read("src-tauri/src/orchestration/domain_dispatch_p2.rs"),
]));

// CR-20: Verify EVERY wire command in schema_export.rs::COMMANDS has an explicit Rust dispatch handler
// across dispatch_cmd.rs, dispatch_ext.rs, and the service request lifecycle (no unimplemented/ghost wire commands!).
const dispatchSources = [
  read("src-tauri/src/orchestration/dispatch_cmd.rs"),
  read("src-tauri/src/orchestration/dispatch_ext.rs"),
  read("src-tauri/src/orchestration/p3_dispatch.rs"),
  read("src-tauri/src/orchestration/service.rs"),
  read("src-tauri/src/orchestration/service_execute.rs"),
].join("\n");
const implemented = new Set();
for (const m of dispatchSources.matchAll(/(?:"([a-z]+\.[a-z_]+)"(?:\s*\|\s*"([a-z]+\.[a-z_]+)")*\s*=>|request\.command\s*==\s*"([a-z]+\.[a-z_]+)")/g)) {
  for (const raw of m[0].matchAll(/"([a-z]+\.[a-z_]+)"/g)) {
    implemented.add(raw[1]);
  }
}
for (const cmd of schemaCommands) {
  if (!implemented.has(cmd)) {
    errors.push(`Wire command '${cmd}' in schema_export.rs::COMMANDS has NO Rust dispatch match arm!`);
  }
}

// Check both directions. A renderer-only entry offers unusable imports,
// while a Core-only entry can hide an otherwise valid signed history page.
const currencySources = [
  read("src-tauri/src/orchestration/billing_currency.rs").match(/fn supported\(currency: &str\) -> bool \{([\s\S]*?)\n\}/)?.[1],
  read("src/lib/orchestration/billingTerms.ts").match(/const currencies = new Set\(\[([\s\S]*?)\]\);/)?.[1],
];
const lists = currencySources.map((source) => [...(source ?? "").matchAll(/"([A-Z]{3})"/g)].map((m) => m[1]).sort());
if (lists.some((list) => !list.includes("USD") || list.length !== new Set(list).size) || lists[0].join() !== lists[1].join()) {
  errors.push("Supported billing currencies differ between the Rust ledger and desktop renderer");
}

// Pin the reviewed list independently of both production copies. Matching
// mistakes in the two projections must not silently authorize a new code.
const billingCatalog = createHash("sha256").update(lists[0].join(" ")).digest("hex");
if (billingCatalog !== "0b9d5f081d87f7714b2e30857b4cba0b350b5ffa26ffc0696f1d4abf8c33a8d3") {
  errors.push("Billing currency catalog differs from the reviewed SIX 2026-09-17 selection");
}

if (errors.length > 0) {
  for (const err of errors) console.error(`CONTRACT DRIFT: ${err}`);
  process.exit(1);
}
console.log(
  `Orchestration contract checks passed: ${schemaCommands.length} wire commands synced & dispatched across schema, Rust, TS IPC, and taomni-cli.`,
);
