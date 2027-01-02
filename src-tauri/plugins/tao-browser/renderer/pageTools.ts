import type { ModuleMenuItem } from "../../../crates/taomni-plugin-api/frontend/ui/ModuleActionMenu";
import type { Translate } from "./control";

export type ToolAction = "showDevTools" | "toggleDevTools" | "closeDevTools" | "inspectElement" | "viewSource";
export type SourceAction = "original" | "snapshot" | "wrap" | "unwrap" | "copy" | "selectAll" | "close";
export type SourceReceipt = { document: number; code: number };
export type Hit = { viewport: number; x: number; y: number; frame: number };
export type ToolStatus = {
  document: number;
  devTools: boolean;
  source: boolean;
  devices: boolean;
  transport?: "restrictedFixture" | "chromeDefault";
  sandboxVerified?: boolean;
  reader?: SourceReceipt;
  open: boolean;
  pending?: ToolAction;
  error?: number;
};
export type ToolDispatch = (action: ToolAction, target: number, hit?: Hit) => boolean;

export class PageTools {
  private flags = 0;
  private lastDocument = 0;
  private request = 0;
  private pending?: { request: number; document: number; action: ToolAction };
  private status: ToolStatus = { document: 0, devTools: false, devices: false, source: false, open: false };

  constructor(private readonly publish: (status: ToolStatus) => void) {}

  private update(change: Partial<ToolStatus>) {
    this.status = { ...this.status, ...change };
    this.publish(this.status);
  }

  capabilities(flags: number, version: number, doc: number) {
    const transport = (version & 0xff00) === 0x200 ? "chromeDefault" :
      (version & 0xff00) === 0x100 ? "restrictedFixture" : undefined;
    const sandboxVerified = !!(version & 0x10000);
    if (!flags || flags > 15 || ![1, 0x101, 0x201, 0x10101, 0x10201].includes(version) ||
        (this.flags && (this.flags !== flags || this.status.transport !== transport)) ||
        (this.status.sandboxVerified && !sandboxVerified)
        || (doc && (doc < this.lastDocument || doc > this.lastDocument + 1))) throw Error("tool-protocol");
    this.flags = flags;
    if (doc) this.lastDocument = doc;
    this.update({ document: doc, transport, sandboxVerified, devTools: !!(flags & 1), source: !!(flags & 2),
      devices: !!(flags & 4), error: undefined });
  }

  command(action: ToolAction, doc: number, hit?: Hit) {
    if (this.pending || this.request >= 0x7fffffff ||
        !(action === "viewSource" ? this.status.source : this.status.devTools)) return;
    if (!doc || doc !== this.status.document || (action === "inspectElement" && !hit)) {
      this.update({ error: doc !== this.status.document ? 6 : 8 });
      return;
    }
    const target = { request: ++this.request, document: doc, action };
    this.pending = target;
    this.update({ pending: action, error: undefined,
      ...(action === "viewSource" && { reader: { document: doc, code: 9 } }) });
    return { kind: "pageTool", ...target, ...(action === "inspectElement" && hit &&
      { x: hit.x, y: hit.y, frame: hit.frame }) };
  }

  source(action: SourceAction, doc: number, dark = false) {
    if (!this.status.source || doc < 1 || doc > this.lastDocument) return;
    const command = { kind: "sourceControl", action, document: doc };
    if (action === "close" || action === "selectAll" || action === "copy") return command;
    if (this.pending || doc !== this.status.document || this.request >= 0x7fffffff) return;
    this.pending = { request: ++this.request, document: doc, action: "viewSource" };
    this.update({ pending: "viewSource", reader: { document: doc, code: 9 } });
    return { ...command, request: this.request, dark };
  }

  receipt(code: number, doc: number, id: number) {
    if (!doc || doc > this.lastDocument || code < 1 || code > 20) throw Error("tool-receipt");
    const p = this.pending;
    if (!id) {
      if (code === 4 && this.status.devTools) return this.update({ open: false });
      if (code === 19 && this.status.source) {
        if (!p && this.status.reader?.document === doc) this.update({ reader: { document: doc, code } });
        return;
      }
      throw Error("unsolicited");
    }
    if (!p || p.request !== id || p.document !== doc) throw Error("tool-owner");
    const source = p.action === "viewSource";
    if (source ? (code < 5 || code === 8) : code > 8) throw Error("tool-capability");
    if (code === 1 || code === 3 || code === 9) return;
    this.pending = undefined;
    if (source) return this.update({ pending: undefined, reader: { document: doc, code } });
    this.update({
      pending: undefined,
      error: doc === this.status.document && code >= 5 && code <= 8 ? code : undefined,
      open: code === 2 || (code !== 4 && this.status.open),
    });
  }
}

export function toolError(error: number, t: Translate) {
  switch (error) {
    case 6: return t("The page changed. Try again on the current document.", "页面已变化，请在当前文档重试。");
    case 7: return t("The tools are busy. Try again shortly.", "工具忙，请稍后重试。");
    case 8: return t("Choose the element again on the page.", "请在页面上重新选择要检查的元素。");
    default: return t("Unable to open developer tools. Try again from More.", "开发者工具无法打开，请从更多菜单重试。");
  }
}

export function isMac() {
  return /Mac/.test(navigator.platform);
}

export function zoomShortcut(event: KeyboardEvent, mac = isMac()) {
  if (event.defaultPrevented || event.isComposing || event.keyCode === 229 || event.altKey ||
      event.getModifierState?.("AltGraph") || (mac ? !event.metaKey || event.ctrlKey : !event.ctrlKey || event.metaKey)) return;
  if (event.key === "+" || event.key === "=" || event.code === "NumpadAdd") return "zoomIn";
  if (event.key === "-" || event.key === "_" || event.code === "NumpadSubtract") return "zoomOut";
  if (event.key === "0" || event.code === "Numpad0") return "zoomReset";
}

export function toolShortcut(event: KeyboardEvent, mac = isMac()): ToolAction | undefined {
  if (event.defaultPrevented || event.isComposing || event.keyCode === 229 ||
    event.getModifierState?.("AltGraph")) return;
  if (!event.altKey && !event.ctrlKey && !event.shiftKey && !event.metaKey && event.key === "F12") {
    return "toggleDevTools";
  }
  if (mac) {
    if (!event.metaKey || !event.altKey || event.shiftKey || event.ctrlKey) return;
    if (event.code === "KeyI") return "showDevTools";
    if (event.code === "KeyU") return "viewSource";
  } else if (event.ctrlKey && !event.metaKey && !event.altKey) {
    if (event.shiftKey && event.key.toLowerCase() === "i") return "showDevTools";
    if (!event.shiftKey && event.key.toLowerCase() === "u") return "viewSource";
  }
}

export function toolFocus(target: EventTarget | null, root: HTMLElement | null) {
  if (!(target instanceof HTMLElement) || !root?.contains(target)) return false;
  if (target.closest('[role="menu"],[role="dialog"],[role="listbox"],dialog,[data-composing="true"]')) return false;
  if (target.matches(".tb-frame textarea")) return true;
  return !target.closest("input,textarea,select,[contenteditable]:not([contenteditable=false]),[role=textbox]");
}

function hint(letter: "I" | "U") {
  const chord = isMac() ? "Meta+Alt+" + letter : (letter === "I" ? "Control+Shift+I" : "Control+U");
  const host = (globalThis as typeof globalThis & {
    __taomniHost?: { formatShortcutDisplay?: (value: string) => string };
  }).__taomniHost;
  return host?.formatShortcutDisplay?.(chord) || chord.replace("Meta+Alt+", "⌘⌥").replace("Control+", "Ctrl+");
}

export function toolItems(status: ToolStatus | undefined, dispatch: ToolDispatch, t: Translate,
  context?: { hit?: Hit }): ModuleMenuItem[] {
  if (!status) return [];
  const disabled = !status.document || !!status.pending;
  const items: ModuleMenuItem[] = [];
  if (status.devTools && !context?.hit) {
    items.push({ label: t("Developer tools", "开发者工具"), disabled, testId: "bv2-devtools",
      detail: hint("I") + " · F12", onClick: () => dispatch("showDevTools", status.document) });
  }
  if (status.source) {
    items.push({ label: t("View page source", "查看网页源代码"), disabled, testId: "bv2-view-source",
      detail: hint("U"), onClick: () => dispatch("viewSource", status.document) });
  }
  if (context?.hit && status.devTools) {
    items.push({ label: t("Inspect element", "检查元素"), disabled, testId: "bv2-inspect-element",
      onClick: () => dispatch("inspectElement", status.document, context.hit) });
  } else if (!context && status.open) {
    items.push({ label: t("Close developer tools", "关闭开发者工具"), disabled, testId: "bv2-close-devtools",
      detail: "F12", onClick: () => dispatch("closeDevTools", status.document) });
  }
  return items;
}
