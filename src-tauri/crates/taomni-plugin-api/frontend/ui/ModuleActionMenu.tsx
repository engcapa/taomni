import { useId, useRef, useState, type ComponentType, type ReactNode, type RefObject } from "react";
import { Button } from "./Button";
import { Modal } from "./Modal";

export interface ModuleMenuItem {
  label: string;
  testId?: string;
  disabled?: boolean;
  detail?: ReactNode;
  checked?: boolean;
  role?: "menuitemradio";
  onClick: () => void;
}

interface ModuleMenuProps {
  anchor: RefObject<HTMLElement | null>;
  ariaLabel: string;
  id: string;
  items: ModuleMenuItem[];
  testId: string;
  onClose: () => void;
}

export function ModuleActionMenu({ label, closeLabel, testId, children, items }: {
  label: string;
  closeLabel: string;
  testId: string;
  children: ReactNode;
  items: readonly ModuleMenuItem[];
}) {
  const id = useId();
  const anchor = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const host = (globalThis as typeof globalThis & {
    __taomniHost?: { ui?: { AnchoredMenu?: ComponentType<ModuleMenuProps> } };
  }).__taomniHost;
  const Menu = host?.ui?.AnchoredMenu;
  const close = () => setOpen(false);
  const actions = items.map((item) => ({
    ...item,
    onClick: () => {
      close();
      anchor.current?.focus();
      item.onClick();
    },
  }));
  return <>
    <Button ref={anchor} variant="ghost" data-testid={testId} aria-label={label}
      aria-haspopup={Menu ? "menu" : "dialog"} aria-expanded={open} aria-controls={Menu && open ? id : undefined}
      onClick={() => setOpen((visible) => !visible)}
      onKeyDown={(event) => {
        if (event.key !== "ArrowDown" || event.nativeEvent.isComposing || event.keyCode === 229) return;
        event.preventDefault();
        setOpen(true);
      }}>
      {children}
    </Button>
    {open && (Menu ? <Menu anchor={anchor} ariaLabel={label} id={id} items={actions}
      testId={testId + "-menu"} onClose={close} />
      : <Modal title={label} testId={testId + "-menu"} initialFocus='[data-module-menu-item]:enabled'
        returnFocus={anchor.current} onCancel={close}
        footer={<Button onClick={close}>{closeLabel}</Button>}>
        {actions.map((item) => <Button key={item.testId ?? item.label} data-module-menu-item="" data-testid={item.testId}
          disabled={item.disabled} aria-pressed={item.checked} onClick={item.onClick}>{item.label}{item.detail}</Button>)}
      </Modal>)}
  </>;
}
