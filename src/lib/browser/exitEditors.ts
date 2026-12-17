// Keep the browser source panes inert between the last native check and
// teardown. Other dialogs (including a cleanup retry) remain interactive.
const locked = new Set<HTMLElement>();

export function freezeExitEditors(_operationId: string) {
  for (const pane of document.querySelectorAll<HTMLElement>(".html-preview")) {
    if (!pane.inert) {
      pane.inert = true;
      locked.add(pane);
    }
  }
}

export function thawExitEditors() {
  for (const pane of locked) pane.inert = false;
  locked.clear();
}
