import { useLayoutEffect, useRef, useState } from "react";
import { Maximize, Minimize, PanelBottomClose, PanelRightClose } from "lucide-react";
import { useViewerLabels } from "../viewer/viewerLabels";
import { IconButton } from "./IconButton";
import "./panelControls.css";

interface Props {
  name: string;
  close?: { id: string; label: string; action: () => void };
  bottom?: boolean;
}

/** Enlarge the existing DOM subtree, keeping editors, PTYs and saved split sizes intact. */
export function PanelControls({ name, close, bottom }: Props) {
  const label = useViewerLabels();
  const anchor = useRef<HTMLSpanElement>(null);
  const [expanded, setExpanded] = useState(false);
  const SizeIcon = expanded ? Minimize : Maximize;
  const CloseIcon = bottom ? PanelBottomClose : PanelRightClose;
  useLayoutEffect(() => {
    if (!expanded) return;
    const panel = anchor.current?.closest<HTMLElement>("[data-expandable-pane]");
    const owner = panel?.closest<HTMLElement>("[data-explorer-owner]") ?? panel?.closest<HTMLElement>("[data-pane-owner]")
      ?? panel?.closest<HTMLElement>("[data-git-owner]");
    if (!panel || !owner) return;
    const ancestors: HTMLElement[] = [];
    for (let node = panel.parentElement; node && node !== owner; node = node.parentElement) {
      ancestors.push(node);
    }
    owner.classList.add("taomni-pane-boundary");
    ancestors.forEach((element) => element.classList.add("taomni-pane-ancestor"));
    panel.classList.add("taomni-pane-expanded");
    return () => {
      // A diff can be expanded inside an already maximized Git sidebar.
      panel.classList.remove("taomni-pane-expanded");
      for (const element of ancestors) {
        if (!element.querySelector(".taomni-pane-expanded")) element.classList.remove("taomni-pane-ancestor");
      }
      if (!owner.querySelector(".taomni-pane-expanded")) owner.classList.remove("taomni-pane-boundary");
    };
  }, [expanded]);
  return <span ref={anchor} className="taomni-pane-actions inline-flex shrink-0 items-center gap-1">
    <IconButton type="button" data-testid={name + "-maximize"} aria-pressed={expanded}
      label={expanded ? label("还原面板", "Restore panel") : label("铺满标签页", "Fill tab")}
      onClick={() => setExpanded(!expanded)}>
      <SizeIcon size={14} />
    </IconButton>
    {close && <IconButton type="button" data-testid={close.id} label={close.label} onClick={close.action}>
      <CloseIcon size={14} />
    </IconButton>}
  </span>;
}
