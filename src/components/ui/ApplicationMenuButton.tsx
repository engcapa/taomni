import { useId, useRef, useState } from "react";
import { Menu } from "lucide-react";
import type { MenuItem } from "../ContextMenu";
import { AnchoredMenu } from "./AnchoredMenu";
import { IconButton } from "./IconButton";

export function ApplicationMenuButton({ label, testId, items }: {
  label: string;
  testId: string;
  items: (opener: HTMLButtonElement) => MenuItem[];
}) {
  const id = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  return <>
    <IconButton ref={trigger} label={label} className="taomni-btn shrink-0" data-variant="ghost"
      data-testid={testId} aria-haspopup="menu" aria-expanded={open} aria-controls={open ? id : undefined}
      onClick={(event) => {
        event.currentTarget.focus({ preventScroll: true });
        setOpen(!open);
      }}
      onKeyDown={(event) => {
        if (event.key !== "ArrowDown" || event.nativeEvent.isComposing || event.keyCode === 229) return;
        event.preventDefault();
        event.stopPropagation();
        setOpen(true);
      }}>
      <Menu size={16} aria-hidden="true" />
    </IconButton>
    {open && trigger.current && <AnchoredMenu id={id} anchor={trigger} ariaLabel={label}
      testId={testId + "-popup"} items={items(trigger.current)} onClose={(reason) => {
        setOpen(false);
        if (reason === "escape") trigger.current?.focus({ preventScroll: true });
      }} />}
  </>;
}
