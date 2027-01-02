import type { PagePort } from "./PageSurface";

// Taking DOM focus for the inspected page's own popup must not blur CEF:
// Channel sends focus through Page::Show, which invalidates the view and
// retires the exact frame bound to Inspect before the user can choose it.
// Keyboard and IME ownership always follow the actual textarea immediately.
export function bindPageFocus(target: HTMLTextAreaElement, menuId: string, port: PagePort,
  visible: () => boolean, source: boolean, clearInput: () => void) {
  let focused = false;
  let inMenu = false;
  const focus = () => {
    if (!visible() || (focused && !inMenu)) return;
    inMenu = false;
    if (!source) port.preedit?.(target);
    if (!focused) port.send({ kind: "focus", focused: true });
    focused = true;
  };
  const release = () => {
    inMenu = false;
    if (focused && visible()) port.send({ kind: "focus", focused: false });
    focused = false;
  };
  const blur = (event?: FocusEvent) => {
    clearInput();
    if (focused && !source && !inMenu) port.preedit?.(null);
    delete target.dataset.composing;
    target.value = "";
    const menu = event && target.ownerDocument.getElementById(menuId);
    if (focused && !source && visible() && menu && event?.relatedTarget === menu) {
      inMenu = true;
      return;
    }
    release();
  };
  // Dialog cleanup can restore focus during a React commit while React
  // suppresses delegated events. Observe the DOM transition synchronously.
  target.addEventListener("focus", focus);
  target.addEventListener("blur", blur);
  return {
    focus,
    blur,
    menuClosed() {
      if (inMenu) release();
    },
    detach() {
      target.removeEventListener("focus", focus);
      target.removeEventListener("blur", blur);
      blur();
    },
  };
}
