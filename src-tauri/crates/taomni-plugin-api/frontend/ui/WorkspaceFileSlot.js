/** Hosts predating workspace toolbars can still load the document renderer. */
export function WorkspaceFileSlot(props) {
  const host = globalThis.__taomniHost;
  return host?.ui?.WorkspaceFileSlot ? host.React.createElement(host.ui.WorkspaceFileSlot, props) : null;
}
