import { describe, it, expect } from "vitest";
import {
  buildAppMenuSpec,
  type AppMenuSpec,
  type MenuNodeSpec,
} from "./nativeAppMenu";

// Identity translator so assertions read against i18n keys, not localized text.
const idT = (key: string) => key;

function submenu(spec: AppMenuSpec, id: string) {
  const found = spec.submenus.find((s) => s.id === id);
  if (!found) throw new Error(`submenu ${id} not found`);
  return found;
}

function flatten(nodes: MenuNodeSpec[]): MenuNodeSpec[] {
  return nodes.flatMap((node) =>
    node.type === "submenu" ? [node, ...flatten(node.items)] : [node],
  );
}

function actions(nodes: MenuNodeSpec[]): string[] {
  const result: string[] = [];
  for (const node of flatten(nodes)) {
    if ("action" in node && typeof node.action === "string") {
      result.push(node.action);
    }
  }
  return result;
}

const baseParams = {
  activeTabClosable: true,
  hasSessions: true,
  quickConnectVisible: false,
  t: idT,
};

describe("buildAppMenuSpec", () => {
  it("exposes the expected top-level menus in order", () => {
    const spec = buildAppMenuSpec(baseParams);
    expect(spec.submenus.map((s) => s.id)).toEqual([
      "app",
      "terminal",
      "sessions",
      "edit",
      "view",
      "x-server",
      "tools",
      "window",
      "help",
    ]);
  });

  it("puts Quit in the app menu, not next to Help", () => {
    const spec = buildAppMenuSpec(baseParams);
    const app = submenu(spec, "app");
    const quit = app.items.find((n) => n.type === "item" && n.id === "quit");
    expect(quit).toBeDefined();
    expect(quit && quit.type === "item" && quit.action).toBe("exit");
    expect(quit && quit.type === "item" && quit.accelerator).toBe("CmdOrCtrl+Q");

    // Help menu must not contain a standalone exit/quit entry.
    const help = submenu(spec, "help");
    expect(actions(help.items)).not.toContain("exit");
  });

  it("never offers compact mode", () => {
    const spec = buildAppMenuSpec(baseParams);
    const allActions = spec.submenus.flatMap((s) => actions(s.items));
    expect(allActions).not.toContain("toggle-compact");
  });

  it("includes a standard Edit menu with routed Undo/Redo/SelectAll and predefined clipboard items", () => {
    const spec = buildAppMenuSpec(baseParams);
    const edit = submenu(spec, "edit");
    const predefined = edit.items
      .filter((n): n is Extract<MenuNodeSpec, { type: "predefined" }> => n.type === "predefined")
      .map((n) => n.item);
    expect(predefined).toEqual(["Cut", "Copy", "Paste"]);
    const routed = edit.items
      .filter((n): n is Extract<MenuNodeSpec, { type: "item" }> => n.type === "item")
      .map((n) => ({ id: n.id, action: n.action, accelerator: n.accelerator }));
    expect(routed).toEqual([
      { id: "edit-undo", action: "edit-undo", accelerator: "CmdOrCtrl+Z" },
      { id: "edit-redo", action: "edit-redo", accelerator: "CmdOrCtrl+Shift+Z" },
      { id: "edit-select-all", action: "edit-select-all", accelerator: "CmdOrCtrl+A" },
    ]);
  });

  it("does not add a competing native accelerator for Project file clipboard actions", () => {
    const spec = buildAppMenuSpec({ ...baseParams, workspaceCommands: [
      { id: "workspace.tree.copy", title: "Copy File", category: "File", keybinding: "Meta+C", enabled: true },
      { id: "workspace.tree.paste", title: "Paste Files", category: "File", keybinding: "Meta+V", enabled: true },
    ] });
    const items = flatten(submenu(spec, "tools").items).filter((node) => node.type === "item" && node.id.startsWith("workspace-command-workspace.tree."));
    expect(items).toHaveLength(2);
    expect(items.every((node) => node.type === "item" && node.accelerator === undefined)).toBe(true);
    expect(submenu(spec, "edit").items.some((node) => node.type === "predefined" && node.item === "Paste")).toBe(true);
  });

  it("includes a standard Window menu", () => {
    const spec = buildAppMenuSpec(baseParams);
    const win = submenu(spec, "window");
    const predefined = win.items
      .filter((n): n is Extract<MenuNodeSpec, { type: "predefined" }> => n.type === "predefined")
      .map((n) => n.item);
    expect(predefined).toContain("Minimize");
    expect(predefined).toContain("BringAllToFront");
  });

  it("disables Close active tab when no closable tab is active", () => {
    const spec = buildAppMenuSpec({ ...baseParams, activeTabClosable: false });
    const terminal = submenu(spec, "terminal");
    const close = terminal.items.find((n) => n.type === "item" && n.id === "close-active");
    expect(close && close.type === "item" && close.enabled).toBe(false);
  });

  it("disables Export sessions when there are no sessions", () => {
    const spec = buildAppMenuSpec({ ...baseParams, hasSessions: false });
    const sessions = submenu(spec, "sessions");
    const exportNode = sessions.items.find(
      (n) => n.type === "submenu" && n.id === "export-sessions",
    );
    expect(exportNode && exportNode.type === "submenu" && exportNode.enabled).toBe(false);
  });

  it("reflects toolbar visibility as checkmarks in the View menu", () => {
    const spec = buildAppMenuSpec({
      ...baseParams,
      quickConnectVisible: true,
    });
    const view = submenu(spec, "view");
    const quick = view.items.find((n) => n.type === "check" && n.id === "toggle-quick-connect");
    expect(quick && quick.type === "check" && quick.checked).toBe(true);
  });

  it("wires import/export actions for every format", () => {
    const spec = buildAppMenuSpec(baseParams);
    const sessions = submenu(spec, "sessions");
    const acts = actions(sessions.items);
    for (const a of [
      "import-json",
      "import-moba",
      "import-csv",
      "download-csv-template",
      "import-openssh",
      "export-json",
      "export-moba",
      "export-csv",
      "export-html",
    ]) {
      expect(acts).toContain(a);
    }
  });

  it("lists local servers and omits packages/macros under Tools", () => {
    const tools = submenu(buildAppMenuSpec(baseParams), "tools");
    const toolActions = actions(tools.items);
    expect(toolActions).toContain("servers");
    expect(toolActions).toContain("tunneling");
    expect(toolActions).toContain("sockscap");
    expect(toolActions).toContain("git");
    expect(toolActions).toContain("code-workspace");
    expect(toolActions).toContain("file-explorer");
    expect(toolActions).toContain("tools");
    expect(toolActions).not.toContain("packages");
    expect(toolActions).not.toContain("macros");
  });

  it("opens the MFA authenticator from Tools, next to the other tool tabs", () => {
    const tools = submenu(buildAppMenuSpec(baseParams), "tools");
    const toolActions = actions(tools.items);
    expect(toolActions).toContain("mfa");
    expect(toolActions.indexOf("mfa")).toBeGreaterThanOrEqual(0);
    const item = tools.items.find((node) => node.type === "item" && node.id === "mfa");
    expect(item).toMatchObject({ label: "menu.mfa", action: "mfa" });
  });

  it("adds active Code Workspace commands as a dynamic Tools submenu", () => {
    const spec = buildAppMenuSpec({
      ...baseParams,
      workspaceCommands: [
        { id: "workspace.findInFiles", title: "Find in Files", category: "Search", keybinding: "Ctrl+Shift+F", enabled: true },
        { id: "workspace.navigateBack", title: "Navigate Back", category: "Navigation", keybinding: "Ctrl+Alt+Left", enabled: false },
      ],
    });
    const tools = submenu(spec, "tools");
    const workspace = tools.items.find((node) => node.type === "submenu" && node.id === "code-workspace-actions");
    expect(workspace?.type).toBe("submenu");
    if (!workspace || workspace.type !== "submenu") return;
    expect(actions(workspace.items)).toEqual([
      "workspace-command:workspace.findInFiles",
      "workspace-command:workspace.navigateBack",
    ]);
    expect(workspace.items[0]).toEqual(expect.objectContaining({
      accelerator: "CmdOrCtrl+Shift+F",
      enabled: true,
    }));
    expect(workspace.items[1]).toEqual(expect.objectContaining({ enabled: false }));
  });

  it("adds Browser after Calculator under Tools", () => {
    const tools = submenu(buildAppMenuSpec(baseParams), "tools");
    const toolActions = actions(tools.items);
    expect(toolActions).toContain("browser");
    expect(toolActions.indexOf("browser")).toBeGreaterThan(toolActions.indexOf("calculator"));
    expect(toolActions.indexOf("browser")).toBeLessThan(toolActions.indexOf("tools"));
    const item = tools.items.find((node) => node.type === "item" && node.id === "browser");
    expect(item).toMatchObject({ label: "menu.browser", action: "browser" });
  });

  it("exposes the browser accelerator menu only while the main window shows the browser", () => {
    const hidden = buildAppMenuSpec(baseParams);
    expect(hidden.submenus.map((s) => s.id)).not.toContain("browser");
    expect(submenu(hidden, "tools").items.some((node) => node.type === "item" && node.id === "browser")).toBe(true);

    const shown = buildAppMenuSpec({ ...baseParams, browserActive: true });
    expect(shown.submenus.map((s) => s.id)).toEqual([
      "app",
      "terminal",
      "sessions",
      "edit",
      "view",
      "browser",
      "x-server",
      "tools",
      "window",
      "help",
    ]);
    const browser = submenu(shown, "browser");
    expect(actions(browser.items)).toEqual([
      "browser:newTab",
      "browser:closeTab",
      "browser:reopen",
      "browser:location",
      "browser:find",
      "browser:bookmark",
      "browser:downloads",
      "browser:history",
      "browser:zoomIn",
      "browser:zoomOut",
      "browser:zoomReset",
    ]);
    const accelerators = new Map(
      flatten(browser.items)
        .filter((node): node is Extract<MenuNodeSpec, { type: "item" }> => node.type === "item")
        .map((node) => [node.action, node.accelerator]),
    );
    expect(accelerators.get("browser:newTab")).toBe("CmdOrCtrl+T");
    expect(accelerators.get("browser:closeTab")).toBe("CmdOrCtrl+W");
    expect(accelerators.get("browser:reopen")).toBe("CmdOrCtrl+Shift+T");
    expect(accelerators.get("browser:location")).toBe("CmdOrCtrl+L");
    expect(accelerators.get("browser:find")).toBe("CmdOrCtrl+F");
    expect(accelerators.get("browser:bookmark")).toBe("CmdOrCtrl+D");
    expect(accelerators.get("browser:downloads")).toBe("CmdOrCtrl+Shift+J");
    expect(accelerators.get("browser:history")).toBeUndefined();
    expect(accelerators.get("browser:zoomIn")).toBe("CmdOrCtrl+=");
    expect(accelerators.get("browser:zoomOut")).toBe("CmdOrCtrl+-");
    expect(accelerators.get("browser:zoomReset")).toBe("CmdOrCtrl+0");
  });

  it("disables Close tab in the browser menu when no browser tab can close", () => {
    const browser = submenu(
      buildAppMenuSpec({ ...baseParams, browserActive: true, activeTabClosable: false }),
      "browser",
    );
    const close = browser.items.find((node) => node.type === "item" && node.id === "browser-close-tab");
    expect(close && close.type === "item" && close.enabled).toBe(false);
  });
});
