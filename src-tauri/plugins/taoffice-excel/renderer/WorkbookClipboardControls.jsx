import { ClipboardPaste, Copy, Scissors } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";

const { React } = globalThis.__taomniHost;

export function workbookClipboardCommands(label, platform, { copy, cut, paste, canCopy, canEdit }) {
  const modifier = platform === "macos" ? "⌘" : "Ctrl+";
  return [
    { id: "paste", label: label("粘贴", "Paste"), shortcut: modifier + "V", onClick: paste, disabled: !canEdit },
    { id: "cut", label: label("剪切", "Cut"), shortcut: modifier + "X", onClick: cut, disabled: !canEdit },
    { id: "copy", label: label("复制", "Copy"), shortcut: modifier + "C", onClick: copy, disabled: !canCopy },
  ];
}

export function WorkbookClipboardControls({ commands }) {
  const [paste, cut, copy] = commands;
  return <div className="taoffice-excel-clipboard">
    <Button className="taoffice-excel-paste" variant="ghost" data-testid="taoffice-excel-home-paste"
      data-taomni-tooltip={paste.label + " (" + paste.shortcut + ")"} disabled={paste.disabled} onClick={paste.onClick}>
      <ClipboardPaste size={20} aria-hidden="true" />{paste.label}
    </Button>
    {[[cut, Scissors], [copy, Copy]].map(([action, Icon]) =>
      <IconButton key={action.id} className="taoffice-ribbon-icon" label={action.label}
        hint={action.label + " (" + action.shortcut + ")"} data-testid={"taoffice-excel-home-" + action.id}
        disabled={action.disabled} onClick={action.onClick}><Icon size={15} aria-hidden="true" /></IconButton>)}
  </div>;
}
