import { useEffect, useId, useState, type ComponentType, type RefObject } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import type { ModuleMenuItem } from "../../../crates/taomni-plugin-api/frontend/ui/ModuleActionMenu";
import { toolItems, type Hit, type ToolDispatch, type ToolStatus } from "./pageTools";
import type { MenuAction, MenuRequest } from "./pageInput";
import type { Translate } from "./control";

type HostMenu = {
  anchor: RefObject<HTMLElement | null>;
  items: ModuleMenuItem[];
  id: string;
  ariaLabel: string;
  testId: string;
  onClose: (reason?: string) => void;
};

export type Location = { left: number; top: number; hit?: Hit; target: ToolStatus; menu?: MenuRequest };

export function PageContextMenu({ location, menuId, input, dispatch, t, dismiss, edit }: {
  edit: (menu: MenuRequest, action: MenuAction | "copyLink") => void;
  location: Location;
  menuId: string;
  input: RefObject<HTMLTextAreaElement | null>;
  dispatch: ToolDispatch;
  t: Translate;
  dismiss: () => void;
}) {
  const [anchor, setAnchor] = useState<HTMLSpanElement | null>(null);
  const id = useId();
  const label = t("Page actions", "网页操作");
  const host = (globalThis as typeof globalThis & {
    __taomniHost?: { ui?: { AnchoredMenu?: ComponentType<HostMenu> } };
  }).__taomniHost;
  const Menu = host?.ui?.AnchoredMenu;
  useEffect(() => {
    const end = () => dismiss();
    window.addEventListener("blur", end);
    window.addEventListener("resize", end);
    document.addEventListener("visibilitychange", end);
    return () => {
      window.removeEventListener("blur", end);
      window.removeEventListener("resize", end);
      document.removeEventListener("visibilitychange", end);
    };
  }, [location]);
  const items: ModuleMenuItem[] = [];
  const menu = location.menu;
  if (menu) {
    const item = (action: MenuAction | "copyLink", testId: string, label: string) =>
      items.push({ label, testId, onClick: () => edit(menu, action) });
    if (menu.link) {
      item("openLink", "bv2-context-link-open", t("Open link in new tab", "在新标签页打开链接"));
      item("copyLink", "bv2-context-link-copy", t("Copy link address", "复制链接地址"));
    }
    if (menu.flags & 4) item("cut", "bv2-context-cut", t("Cut", "剪切"));
    if (menu.flags & 8) item("copy", "bv2-context-copy", t("Copy", "复制"));
    if (menu.flags & 16) item("paste", "bv2-context-paste", t("Paste", "粘贴"));
    if (menu.flags & 64) item("selectAll", "bv2-context-select-all", t("Select all", "全选"));
  }
  items.push(...toolItems(location.target, (...params) => {
    try {
      return dispatch(...params);
    } finally {
      dismiss();
    }
  }, t, location));
  if (!Menu) {
    return <Modal title={label} testId="bv2-context" initialFocus='[data-page-action]:enabled'
      returnFocus={input.current} onCancel={dismiss}
      footer={<Button onClick={dismiss}>{t("Close", "关闭")}</Button>}>
      {items.map((item) => <Button key={item.testId} data-testid={item.testId} data-page-action=""
        disabled={item.disabled} onClick={item.onClick}>{item.label}{item.detail}</Button>)}
    </Modal>;
  }
  return <>
    <span ref={setAnchor} aria-hidden="true" style={{
      position: "fixed", left: location.left, top: location.top, pointerEvents: "none",
    }} />
    {anchor && <Menu anchor={{ current: anchor }} ariaLabel={label} items={items}
      id={menu && location.hit ? menuId : id} testId="bv2-context" onClose={(reason) => {
        if (reason === "escape") input.current?.focus({ preventScroll: true });
        dismiss();
      }} />}
  </>;
}
