// Operates only the AppKit file panel belonging to this invocation's QA executable.
ObjC.import("AppKit");
const env = $.NSProcessInfo.processInfo.environment;
const readEnv = (key) => ObjC.unwrap(env.objectForKey(key));
const application = readEnv("QA_PICKER_APPLICATION");
const path = readEnv("QA_PICKER_PATH");
const title = readEnv("QA_PICKER_TITLE");
const events = Application("System Events");
const log = (stage) => console.log("native_folder_dialog: " + stage);
const kind = readEnv("QA_PICKER_KIND") || "folder";
const actionNames = kind === "save" ? ["Save"] : ["Open", "Choose", "Select", "Select Folder"];
const parentPath = readEnv("QA_PICKER_DIRECTORY") || path;
const filename = readEnv("QA_PICKER_FILENAME");
// NSWorkspace supplies the executable URL without ps argv truncation or a
// frontmost-process fallback, which can resolve to the automation host itself.
const applications = $.NSWorkspace.sharedWorkspace.runningApplications;
const owners = [];
for (let i = 0; i < applications.count; i++) {
  const candidate = applications.objectAtIndex(i);
  try {
    if (ObjC.unwrap(candidate.executableURL.path) === application) owners.push(Number(candidate.processIdentifier));
  } catch (_) { }
}
if (owners.length !== 1) throw new Error("No unique process for the QA executable: " + JSON.stringify(owners));
// Calling a JXA collection can re-resolve its results by application
// name. Keep every element indexed below the PID-scoped process instead.
const indexed = (collection) => Array.from({length: collection.length}, (_, i) => collection[i]);
const process = events.processes.whose({ unixId: owners[0] })[0];
log("owned process " + owners[0]);
const layoutRoles = new Set([
  "AXGroup", "AXLayoutArea", "AXLayoutItem", "AXPane", "AXRemoteElement", "AXRemoteView",
  "AXScrollArea", "AXSplitGroup", "AXUnknown", "AXView",
]);
const safely = (read, fallback) => {
  try { return read(); } catch (_) { return fallback; }
};
const elements = (owner) => safely(() => indexed(owner.uiElements), []);
const role = (node) => safely(() => node.role(), "");
function controls(owner, collection, expectedRole) {
  const typed = safely(() => indexed(owner[collection]), []);
  return typed.length ? typed : elements(owner).filter((node) => role(node) === expectedRole);
}
function nativeContainers(owner) {
  const nodes = [owner];
  for (let depth = 0, start = 0; depth < 6 && start < nodes.length; depth++) {
    const end = nodes.length;
    for (let i = start; i < end; i++) {
      // These roots belong to an identified OS sheet or native modal window.
      // Do not enter WebView, outline or table content below those roots.
      const layouts = elements(nodes[i]).filter((node) => layoutRoles.has(role(node)));
      nodes.push(...(layouts.length ? layouts : safely(() => indexed(nodes[i].groups), [])));
    }
    start = end;
  }
  return nodes;
}
function nativeControls(owner, collection, expectedRole) {
  return nativeContainers(owner).flatMap((node) => controls(node, collection, expectedRole));
}
function actionPair(all) {
  const actions = all.filter(button => safely(() => actionNames.includes(button.name()), false));
  const cancel = all.filter(button => safely(() => button.name() === "Cancel", false));
  return actions.length === 1 && cancel.length === 1 ? {action: actions[0], cancel: cancel[0]} : null;
}
function panelActions(owner) {
  // The root's own exact Save/Open and Cancel controls belong to the actual
  // OS panel. Prefer them without walking the file list (AX queries can stall
  // while Finder populates the new directory). Remote panels require the
  // existing native-layout-only traversal; never enter document content.
  const direct = actionPair(controls(owner, "buttons", "AXButton"));
  const pair = direct || actionPair(nativeControls(owner, "buttons", "AXButton"));
  return pair ? {owner, ...pair} : null;
}
function candidatePanels() {
  const panels = [];
  for (const window of indexed(process.windows)) {
    panels.push(...controls(window, "sheets", "AXSheet"));
    try {
      if (["AXDialog", "AXSystemDialog"].includes(window.subrole()) || [title, ...actionNames].includes(window.name())) {
        panels.push(window);
      } else if (window.attributes.byName("AXModal").value() === true) {
        panels.push(window);
      }
    } catch (_) { }
  }
  return panels;
}
function findPanel() {
  const owned = candidatePanels().map(panelActions).filter(Boolean);
  return owned.length === 1 ? owned[0] : null;
}
function waitFor(probe, description, timeout = 10000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    try { const result = probe(); if (result) return result; } catch (_) { }
    delay(0.1);
  }
  throw new Error(description);
}
function locationField(panel) {
  const direct = controls(panel, "sheets", "AXSheet");
  const candidates = direct.length ? direct : nativeControls(panel, "sheets", "AXSheet");
  for (const window of indexed(process.windows)) {
    try { if (window.subrole() === "AXDialog" && window.name() !== title) candidates.push(window); } catch (_) { }
  }
  for (const sheet of candidates) {
    for (const node of nativeContainers(sheet)) {
      const fields = controls(node, "textFields", "AXTextField");
      if (fields.length === 1) return fields[0];
      const combos = controls(node, "comboBoxes", "AXComboBox");
      if (combos.length === 1) {
        const entry = controls(combos[0], "textFields", "AXTextField");
        return entry.length === 1 ? entry[0] : combos[0];
      }
    }
  }
  return null;
}
function enabledFields(fields) {
  return fields.filter(field => safely(() => field.enabled(), false));
}
function isFilename(field) {
  const identifier = safely(() => field.attributes.byName("AXIdentifier").value(), "");
  const description = safely(() => field.description(), "");
  return /save|name/i.test(identifier) || /save as|name/i.test(description);
}
function filenameField(owner) {
  const direct = enabledFields(controls(owner, "textFields", "AXTextField")).filter(isFilename);
  if (direct.length === 1) return direct[0];
  const candidates = enabledFields(nativeControls(owner, "textFields", "AXTextField"));
  const named = candidates.filter(isFilename);
  const populated = candidates.filter(field => safely(() => !!field.value(), false));
  const target = named.length ? named : populated;
  if (target.length !== 1) throw new Error("NSSavePanel filename field is not unique");
  return target[0];
}
function describePanel(panel) {
  try {
    return {
      rootRole: role(panel),
      children: elements(panel).slice(0, 12).map(role),
      buttons: controls(panel, "buttons", "AXButton").map((button) => ({
        name: safely(() => button.name(), null), enabled: safely(() => button.enabled(), null),
      })),
      sheets: controls(panel, "sheets", "AXSheet").map((sheet) => ({
        name: safely(() => sheet.name(), null), role: role(sheet),
      })),
    };
  } catch (error) { return String(error); }
}
const screenshot = readEnv("QA_PICKER_SCREENSHOT");
function captureScreenshot() {
  if (!screenshot) return;
  const capture = $.NSTask.alloc.init;
  capture.launchPath = "/usr/sbin/screencapture";
  capture.arguments = ["-x", screenshot];
  capture.launch;
  capture.waitUntilExit;
  if (Number(capture.terminationStatus) !== 0) throw new Error("Could not capture the owned folder chooser");
}
let panel;
try {
  panel = waitFor(findPanel, "No unique file chooser owned by the QA executable", 20000);
} catch (error) {
  try {
    log("AX windows " + JSON.stringify(indexed(process.windows).map((window) => ({
      name: window.name(), role: window.role(), subrole: window.subrole(), contents: describePanel(window),
    }))));
    log("AX candidate panels " + JSON.stringify(candidatePanels().slice(0, 4).map(describePanel)));
  } catch (_) { }
  try { captureScreenshot(); } catch (_) { }
  throw error;
}
log("owned AppKit file panel found");
if (!process.frontmost()) process.frontmost = true;
waitFor(() => process.unixId() === owners[0] && process.frontmost(), "QA file panel did not become foreground", 2000);
function assertOwner() {
  if (process.unixId() !== owners[0] || !process.frontmost()) throw new Error("QA file panel lost focus");
}
assertOwner();
captureScreenshot();
try {
  const cancelAfterPath = readEnv("QA_PICKER_CANCEL_AFTER_PATH") === "1";
  if (readEnv("QA_PICKER_ACTION") === "cancel" && !cancelAfterPath) {
    assertOwner();
    if (!panel.cancel.enabled()) throw new Error("Native chooser cancel button unavailable");
    panel.cancel.click();
  } else {
    assertOwner();
    events.keystroke("g", { using: ["command down", "shift down"] });
    // The initial panel was uniquely identified, so only inspect its nested
    // Go to Folder sheet; do not rescan Save/Open buttons on every poll.
    const field = waitFor(() => locationField(panel.owner), "Go to Folder location field unavailable");
    const location = kind === "save" ? parentPath : path;
    field.value = location;
    if (field.value() !== location) throw new Error("Go to Folder did not retain the complete path");
    assertOwner();
    events.keyCode(36);
    log("Go to Folder submitted");
    waitFor(() => !field.exists(), "Go to Folder did not finish navigation");
    log("Go to Folder sheet closed");
    // Open panels can temporarily stop enumerating buttons while the
    // directory refreshes. Keep the original PID-scoped specifiers.
    const current = kind === "save"
      ? waitFor(findPanel, "Native chooser unavailable after directory navigation") : panel;
    assertOwner();
    if (kind === "save") {
      const name = filenameField(current.owner);
      name.value = filename;
      if (name.value() !== filename) throw new Error("NSSavePanel did not retain filename");
      log("Save filename verified");
    }
    const target = cancelAfterPath ? current.cancel : current.action;
    waitFor(() => target.enabled(), "Native chooser action button unavailable");
    // Re-resolve the unique owned panel once immediately before input. Its
    // actual filename must still match; never accept another modal or replay.
    const confirm = kind === "save"
      ? waitFor(findPanel, "Native chooser changed before action") : panel;
    if (candidatePanels().length !== 1) throw new Error("Native chooser changed before action");
    assertOwner();
    if (kind === "save" && filenameField(confirm.owner).value() !== filename) {
      throw new Error("NSSavePanel filename changed before action");
    }
    const button = cancelAfterPath ? confirm.cancel : confirm.action;
    const labels = cancelAfterPath ? ["Cancel"] : actionNames;
    if (!labels.includes(button.name()) || !button.enabled()) throw new Error("Native chooser action became unavailable");
    button.click();
  }
  // Closing the actual native modal is a stronger (and much cheaper) check
  // than rescanning its entire old directory for the former buttons.
  waitFor(() => candidatePanels().length === 0, "Folder chooser did not close");
} catch (error) {
  log("AX panel state " + JSON.stringify(candidatePanels().slice(0, 4).map(describePanel)));
  throw error;
}
log("chooser action submitted");
JSON.stringify({ transport: "macOS Accessibility and OS keyboard", pid: owners[0], application });
