import { pageZoomCommands, zoomBinding } from "./pageZoom";
import { t as translate } from "./i18n";
import type { AppMenuSpec, BuildAppMenuParams, MenuNodeSpec } from "./nativeAppMenuSpec";

export type { AppMenuSpec, BuildAppMenuParams, MenuActionId, MenuNodeSpec, PredefinedKind } from "./nativeAppMenuSpec";
export { appMenuInstallationReady, installAppMenu } from "./nativeAppMenuInstaller";

/**
 * Build the macOS application-menu spec. Pure: no Tauri imports, no side
 * effects — safe to snapshot in unit tests. Compact mode is intentionally
 * absent (removed on macOS); Quit lives in the app menu, not next to Help.
 */
export function buildAppMenuSpec(params: BuildAppMenuParams): AppMenuSpec {
  const {
    activeTabClosable,
    hasSessions,
    quickConnectVisible,
    workspaceCommands = [],
    browserActive = false,
    t = translate,
  } = params;

  const appMenu: MenuNodeSpec[] = [
    { type: "item", id: "about", label: t("menu.aboutTaomni"), action: "help" },
    { type: "separator" },
    { type: "predefined", item: "Services", label: t("menu.services") },
    { type: "separator" },
    { type: "predefined", item: "Hide", label: t("menu.hide") },
    { type: "predefined", item: "HideOthers", label: t("menu.hideOthers") },
    { type: "predefined", item: "ShowAll", label: t("menu.showAll") },
    { type: "separator" },
    {
      type: "item",
      id: "quit",
      label: t("menu.quit"),
      action: "exit",
      accelerator: "CmdOrCtrl+Q",
    },
  ];

  const terminalMenu: MenuNodeSpec[] = [
    { type: "item", id: "new-terminal", label: t("menu.newLocalTerminal"), action: "new-terminal" },
    { type: "item", id: "new-session", label: t("menu.newRemoteSession"), action: "new-session" },
    { type: "separator" },
    {
      type: "item",
      id: "close-active",
      label: t("menu.closeActiveTab"),
      action: "close-active",
      enabled: activeTabClosable,
    },
  ];

  const sessionsMenu: MenuNodeSpec[] = [
    { type: "item", id: "sessions-new", label: t("menu.newSession"), action: "new-session" },
    { type: "item", id: "sessions-show", label: t("menu.showSessions"), action: "sessions" },
    { type: "item", id: "sessions-reload", label: t("menu.reloadSessions"), action: "reload-sessions" },
    { type: "separator" },
    {
      type: "submenu",
      id: "import-sessions",
      label: t("menu.importSessions"),
      items: [
        { type: "item", id: "import-json", label: t("menu.importTaomni"), action: "import-json" },
        { type: "item", id: "import-moba", label: t("menu.importMobaXterm"), action: "import-moba" },
        { type: "item", id: "import-csv", label: t("menu.importCsv"), action: "import-csv" },
        { type: "item", id: "download-csv-template", label: t("menu.downloadCsvTemplate"), action: "download-csv-template" },
        { type: "item", id: "import-openssh", label: t("menu.importOpenSsh"), action: "import-openssh" },
      ],
    },
    {
      type: "submenu",
      id: "export-sessions",
      label: t("menu.exportSessions"),
      enabled: hasSessions,
      items: [
        { type: "item", id: "export-json", label: t("menu.exportTaomni"), action: "export-json" },
        { type: "item", id: "export-moba", label: t("menu.exportMobaXterm"), action: "export-moba" },
        { type: "item", id: "export-csv", label: t("menu.exportCsv"), action: "export-csv" },
        { type: "item", id: "export-html", label: t("menu.exportHtml"), action: "export-html" },
      ],
    },
  ];

  // Undo, Redo, and Select All use explicit accelerators so macOS routes them to a
  // focused sandboxed Craft canvas when active, and falls back to AppKit's responder
  // chain (undo:/redo:/selectAll:) for every DOM, editor, diagram, and system panel.
  const editMenu: MenuNodeSpec[] = [
    { type: "item", id: "edit-undo", label: t("menu.undo"), action: "edit-undo", accelerator: "CmdOrCtrl+Z" },
    { type: "item", id: "edit-redo", label: t("menu.redo"), action: "edit-redo", accelerator: "CmdOrCtrl+Shift+Z" },
    { type: "separator" },
    { type: "predefined", item: "Cut", label: t("menu.cut") },
    { type: "predefined", item: "Copy", label: t("menu.copy") },
    { type: "predefined", item: "Paste", label: t("menu.paste") },
    { type: "item", id: "edit-select-all", label: t("menu.selectAll"), action: "edit-select-all", accelerator: "CmdOrCtrl+A" },
  ];

  const viewMenu: MenuNodeSpec[] = [
    // The focused content owns the physical key (including the IDEA bookmark exception).
    ...pageZoomCommands.map(({ id, label, key }): MenuNodeSpec => ({
      type: "item", id, label: `${t(label)}    ${zoomBinding(key, true)}`, action: id,
    })),
    { type: "separator" },
    { type: "check", id: "toggle-quick-connect", label: t("menu.quickConnectToolbar"), action: "toggle-quick-connect", checked: quickConnectVisible },
    { type: "separator" },
    { type: "item", id: "toggle-sidebar", label: t("menu.toggleSidebar"), action: "view" },
    { type: "item", id: "split", label: t("menu.splitTerminal"), action: "split" },
  ];

  const xServerMenu: MenuNodeSpec[] = [
    { type: "item", id: "toggle-xserver", label: t("menu.toggleXServer"), action: "toggle-xserver" },
  ];

  // Browser accelerator menu (design §3.3/§9). It exists only while the main
  // window shows the browser so CmdOrCtrl+T/W/L/F/D/J/+ /- /0 never steal
  // strokes from editors, terminals or other surfaces.
  const browserMenu: MenuNodeSpec[] = browserActive ? [
    { type: "item", id: "browser-new-tab", label: t("browser.newTab"), action: "browser:newTab", accelerator: "CmdOrCtrl+T" },
    { type: "item", id: "browser-close-tab", label: t("browser.closeTab"), action: "browser:closeTab", accelerator: "CmdOrCtrl+W", enabled: activeTabClosable },
    { type: "item", id: "browser-reopen-closed-tab", label: t("browser.reopenClosedTab"), action: "browser:reopen", accelerator: "CmdOrCtrl+Shift+T" },
    { type: "separator" },
    { type: "item", id: "browser-focus-address", label: t("browser.focusAddress"), action: "browser:location", accelerator: "CmdOrCtrl+L" },
    { type: "item", id: "browser-find", label: t("browser.find"), action: "browser:find", accelerator: "CmdOrCtrl+F" },
    { type: "item", id: "browser-add-bookmark", label: t("browser.addBookmark"), action: "browser:bookmark", accelerator: "CmdOrCtrl+D" },
    { type: "item", id: "browser-downloads", label: t("browser.downloads"), action: "browser:downloads", accelerator: "CmdOrCtrl+Shift+J" },
    { type: "item", id: "browser-history", label: t("browser.history"), action: "browser:history" },
    { type: "separator" },
    { type: "item", id: "browser-zoom-in", label: t("browser.zoomIn"), action: "browser:zoomIn", accelerator: "CmdOrCtrl+=" },
    { type: "item", id: "browser-zoom-out", label: t("browser.zoomOut"), action: "browser:zoomOut", accelerator: "CmdOrCtrl+-" },
    { type: "item", id: "browser-zoom-reset", label: t("browser.zoomReset"), action: "browser:zoomReset", accelerator: "CmdOrCtrl+0" },
  ] : [];

  const toolsMenu: MenuNodeSpec[] = [
    { type: "item", id: "servers", label: t("servers.dialogTitle"), action: "servers" },
    { type: "item", id: "tunneling", label: t("menu.tunneling"), action: "tunneling" },
    { type: "item", id: "sockscap", label: t("menu.sockscap"), action: "sockscap" },
    { type: "item", id: "git", label: t("menu.gitRepository"), action: "git" },
    { type: "item", id: "code-workspace", label: t("menu.codeWorkspace"), action: "code-workspace" },
    { type: "item", id: "file-explorer", label: t("menu.fileExplorer"), action: "file-explorer" },
    { type: "item", id: "mail-unified", label: t("tabs.mailUnified"), action: "mail-unified" },
    { type: "item", id: "mfa", label: t("menu.mfa"), action: "mfa" },
    { type: "item", id: "calculator", label: t("menu.calculator"), action: "calculator" },
    { type: "item", id: "browser", label: t("menu.browser"), action: "browser" },
    { type: "item", id: "network-tools", label: t("menu.networkTools"), action: "tools" },
    { type: "separator" },
    { type: "item", id: "settings", label: t("menu.settings"), action: "settings", accelerator: "CmdOrCtrl+," },
  ];
  if (workspaceCommands.length > 0) {
    toolsMenu.splice(toolsMenu.length - 2, 0,
      { type: "separator" },
      {
        type: "submenu",
        id: "code-workspace-actions",
        label: t("menu.codeWorkspaceActions"),
        items: workspaceCommands.map((command): MenuNodeSpec => ({
          type: "item",
          id: `workspace-command-${command.id}`,
          label: command.title,
          action: `workspace-command:${command.id}`,
          enabled: command.enabled,
          // File clipboard keys belong to the focused tree/WebView responder.
          // A second global accelerator here would compete with predefined Edit.
          ...(command.keybinding && !/^workspace\.tree\.(copy|cut|paste)$/.test(command.id)
            ? { accelerator: command.keybinding.replace(/^Ctrl\+/, "CmdOrCtrl+") } : {}),
        })),
      },
    );
  }

  const windowMenu: MenuNodeSpec[] = [
    { type: "predefined", item: "Minimize", label: t("menu.windowMinimize") },
    { type: "predefined", item: "Maximize", label: t("menu.windowZoom") },
    { type: "separator" },
    { type: "predefined", item: "BringAllToFront", label: t("menu.bringAllToFront") },
  ];

  const helpMenu: MenuNodeSpec[] = [
    { type: "item", id: "help-about", label: t("menu.aboutTaomni"), action: "help" },
  ];

  return {
    submenus: [
      { id: "app", label: t("menu.appMenu"), items: appMenu },
      { id: "terminal", label: t("menu.terminal"), items: terminalMenu },
      { id: "sessions", label: t("menu.sessions"), items: sessionsMenu },
      { id: "edit", label: t("menu.edit"), items: editMenu },
      { id: "view", label: t("menu.view"), items: viewMenu },
      ...(browserActive ? [{ id: "browser", label: t("menu.browser"), items: browserMenu }] : []),
      { id: "x-server", label: t("menu.xserver"), items: xServerMenu },
      { id: "tools", label: t("menu.tools"), items: toolsMenu },
      { id: "window", label: t("menu.window"), items: windowMenu },
      { id: "help", label: t("menu.help"), items: helpMenu },
    ],
  };
}
