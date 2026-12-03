/** Hosts predating workspace toolbars can still load the document renderer. */
export function WorkspaceFileSlot() {
  const host = globalThis.__taomniHost;
  return host?.ui?.WorkspaceFileSlot ? host.React.createElement(host.ui.WorkspaceFileSlot) : null;
}
