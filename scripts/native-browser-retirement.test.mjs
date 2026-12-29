import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { nativeCommands } from "./refactor-contracts.mjs";

const root = new URL("../", import.meta.url);
const read = file => readFileSync(new URL(file, root), "utf8");
const native = file => read(`src-tauri/${file}`);

// The 48 original handlers plus the two handoff operations added during
// Phase 0 are the exact predicate at 145250ab26a2154fcd1c7a60f43f3c00de59e026.
// A future mode or a history edit must not silently narrow this inventory.
function retired() {
  const inventory = read("docs-feature/tao-browser-v2/legacy-compatibility-inventory.md");
  const names = new Set(["browser_retire_empty_main", "browser_transfer_pending"]);
  for (const match of inventory.matchAll(/^\|\s+`(browser_[a-z_]+)`\s+\|/gm)) names.add(match[1]);
  const sorted = [...names].sort();
  assert.equal(sorted.length, 50);
  assert.equal(createHash("sha256").update(sorted.join("\n") + "\n").digest("hex"),
    "32973cf26d29760f92d610591f6e0cc374c62438e39b74396121bc0640f450dc");
  return sorted;
}

test("all retired Browser names leave the native catalog and its dedicated dispatcher", () => {
  const routed = new Set(nativeCommands().map(entry => entry.name));
  const dispatcher = native("src/commands/mod.rs");
  for (const name of retired()) {
    assert.ok(!routed.has(name), `registered retired handler ${name}`);
    assert.ok(!dispatcher.includes(`"${name}"`), `direct retired route ${name}`);
  }
  // The old independent predicate was outside the ordinary command catalog.
  assert.ok(!dispatcher.includes("browser::commands::handles"));
  for (const command of [
    "viewer_local_html", "viewer_local_html_cancel_grant", "core_document_policy",
    "save_app_proxy_config", "get_app_proxy_config", "open_detached_window",
    "exit_app", "restart_app", "plugin_mfa_migrate_and_restart",
  ]) assert.ok(routed.has(command), `lost Core command ${command}`);
});

test("detached preview and application capabilities outlive the retired browser shell", () => {
  const directory = fileURLToPath(new URL("src-tauri/capabilities/", root));
  const capabilities = readdirSync(directory).filter(file => file.endsWith(".json"))
    .map(file => JSON.parse(native(`capabilities/${file}`)));
  for (const cap of capabilities) {
    assert.notEqual(cap.identifier, "browser");
    for (const label of [...cap.windows ?? [], ...cap.webviews ?? []]) {
      assert.ok(!label.startsWith("browser-") && label !== "*", `unexpected shell grant ${label}`);
    }
  }
  assert.deepEqual(capabilities.find(cap => cap.identifier === "html-preview").windows, ["html-preview-*"]);
  assert.deepEqual(capabilities.find(cap => cap.identifier === "updater").windows, ["main"]);
});

test("Core keeps the app WebView, isolated preview and shared networking crates", () => {
  const application = native("src/lib.rs");
  assert.doesNotMatch(application, /^mod browser;/m);
  assert.ok(!native("src/state/core.rs").includes("BrowserRuntime"));
  assert.ok(!native("build.rs").includes("fetch_guard"));
  assert.ok(!native("src/main.rs").includes("linux_webkit_launch"));
  assert.ok(native("src/main.rs").includes("linux_startup::prepare_desktop_environment"));
  assert.ok(application.includes("webview_recovery::install"));
  assert.ok(application.includes("viewer::local_html::protocol::register_protocol"));
  for (const name of ["taomni-browser-http1", "taomni-browser-routing", "taomni-egress-forwarder"]) {
    assert.ok(native("Cargo.toml").includes(`"crates/${name}"`));
    assert.ok(existsSync(new URL(`src-tauri/crates/${name}/Cargo.toml`, root)));
  }
});
