import { useEffect, useId, useState, type ComponentType, type RefObject } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import type { ModuleMenuItem } from "../../../crates/taomni-plugin-api/frontend/ui/ModuleActionMenu";
import { toolItems, type Hit, type ToolDispatch, type ToolStatus } from "./pageTools";
import type { Translate } from "./control";

type HostMenu = {
  anchor: RefObject<HTMLElement | null>;
  items: ModuleMenuItem[];
  id: string;
  ariaLabel: string;
  testId: string;
  onClose: () => void;
};

export type Location = { left: number; top: number; hit?: Hit; target: ToolStatus };

export function PageContextMenu({ location, input, dispatch, t, dismiss }: {
  location: Location;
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
  const items = toolItems(location.target, (...params) => {
    dismiss();
    return dispatch(...params);
  }, t, location);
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
      id={id} testId="bv2-context" onClose={dismiss} />}
  </>;
}
