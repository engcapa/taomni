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

test("native lifecycle IPC checks the invoking shell before reviewing or preparing work", () => {
  const guard = native("src/windowing/origin.rs");
  assert.match(guard, /fn require_lifecycle_owner\([\s\S]*?main_shell_allowed\(app, window\)/);
  for (const [file, command, action] of [
    ["src/lib.rs", "exit_app", "shutdown::request("],
    ["src/commands/application.rs", "restart_app", "shutdown::request("],
    ["src/sockscap/recovery_service/update.rs", "sockscap_prepare_for_update", "prepare_update_locked("],
    ["src/commands/plugin.rs", "plugin_mfa_migrate_and_restart", "document_lifecycle::require_approval("],
  ]) {
    const text = native(file);
    const start = text.indexOf(`async fn ${command}(`);
    assert.notEqual(start, -1);
    const body = text.slice(start, text.indexOf("\n}", start));
    const check = body.indexOf("origin::require_lifecycle_owner(");
    assert.match(body, /window: tauri::WebviewWindow/);
    assert.ok(check > 0 && check < body.indexOf(action), command);
    assert.match(body, /origin::require_lifecycle_owner\(&app(?:_handle)?, &window\)\?;/);
    if (command === "plugin_mfa_migrate_and_restart") {
      const protection = body.indexOf("zeroize::Zeroizing::new(master_password)");
      assert.ok(protection >= 0 && protection < check);
      const recheck = body.lastIndexOf("origin::require_lifecycle_owner(");
      assert.ok(recheck > body.indexOf("MfaRestart::prepare("));
      assert.ok(recheck < body.indexOf("shutdown::request("));
    }
  }
  const recovery = native("src/webview_recovery/mod.rs");
  assert.match(recovery, /CloseChoice::Exit =>[\s\S]*?shutdown::request\([\s\S]*?ExitAction::Quit\(None\)/);
});

test("Core admits one reviewed relaunch before touching update network state", () => {
  const shutdown = native("src/runtime/shutdown.rs");
  const review = shutdown.indexOf("document_lifecycle::require_approval(&app, approval.as_deref())?;");
  const gate = shutdown.indexOf("app.state::<crate::app_exit::ExitGate>()");
  const cleanup = shutdown.indexOf("crate::sockscap::prepare_for_relaunch(");
  assert.ok(review > 0 && review < gate && gate < cleanup);
  assert.match(shutdown, /let relaunch = matches!\(\s*&action,\s*ExitAction::Restart\(_\) \| ExitAction::InstallUpdate\(_, _\)\s*\);/);
  assert.match(shutdown, /if relaunch \{\s*crate::sockscap::prepare_for_relaunch\([\s\S]*?approval\.as_deref\(\),?\s*\)\s*\.await\?;/);
  assert.ok(cleanup < shutdown.indexOf("crate::sockscap::prepare_for_exit("));
  assert.ok(cleanup < shutdown.indexOf("document_lifecycle::prepare(&app, approval.as_deref())"));
  assert.equal(shutdown.match(/sockscap::prepare_for_relaunch\(/g)?.length, 1);

  const update = native("src/sockscap/recovery_service/update.rs");
  const start = update.indexOf("async fn prepare_for_relaunch(");
  assert.notEqual(start, -1);
  const body = update.slice(start, update.indexOf("\n}", start));
  const lock = body.indexOf("document_lifecycle::reviewed_relaunch_lock(");
  assert.ok(lock > 0 && lock < body.indexOf("prepare_update_locked("));
  assert.match(body, /&state\.legacy\.sockscap\.operation,\s*&state\.core\.local_html,\s*approval,?\s*\)\s*\.await\?;/);
  assert.match(body, /prepare_update_locked\(app, state\.clone\(\), None\)\.await/);
});

test("installers which exit cannot bypass the Core document exit gate", () => {
  const capabilities = readdirSync(new URL("src-tauri/capabilities/", root))
    .filter(file => file.endsWith(".json"))
    .map(file => JSON.parse(native("capabilities/" + file)));
  const grants = capabilities.filter(cap => cap.permissions.some(permission => {
    const id = typeof permission === "string" ? permission : permission.identifier;
    return /^updater:(?:default|allow-(?:install|download-and-install))$/.test(id);
  }));
  assert.deepEqual(grants.map(cap => [cap.windows, cap.platforms]), [[["main"], ["linux", "macOS"]]]);
  const controller = native("src/update/exit_install.rs");
  for (const name of ["updater_download_for_exit", "updater_install_on_exit"]) {
    assert(nativeCommands().some(command => command.name === name));
    const body = controller.split("pub(crate) async fn " + name + "(")[1].split("\n}")[0];
    assert(body.indexOf("require_lifecycle_owner(") >= 0);
    assert(body.indexOf("require_lifecycle_owner(") < body.indexOf("resources_table()"));
    assert(!body.includes(".install("));
  }
  const shutdown = native("src/runtime/shutdown.rs");
  assert(shutdown.includes("ExitAction::InstallUpdate("));
  const commit = shutdown.split("let _guard = guard;")[1];
  assert(commit.indexOf("documents") < commit.indexOf("pending.install_after_shutdown()"));
  assert(commit.indexOf("allow_platform_exit()") < commit.indexOf("pending.install_after_shutdown()"));
});
