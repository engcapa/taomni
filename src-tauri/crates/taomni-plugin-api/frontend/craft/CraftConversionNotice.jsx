import { TriangleAlert } from "lucide-react";
import { Button } from "../ui/Button";

export function CraftConversionNotice({ sourceFormat, format, label, phase, message, canSave, save }) {
  const target = format.toUpperCase();
  const original = sourceFormat.toUpperCase();
  const outputName = phase === "saved" ? message.split(/[\\/]/).pop() : "";
  const busy = phase === "saving";
  return <div className="flex shrink-0 flex-wrap items-center gap-2 px-2 py-1"
    style={{ color: "var(--taomni-warning-text)", background: "var(--taomni-warning-bg)", fontSize: "var(--taomni-fs-small)" }}>
    <TriangleAlert size={16} aria-hidden="true" />
    <span data-testid="taoffice-craft-conversion" role="status">
      {label(`已将 ${original} 导入为 ${target}。复杂版式可能变化。`, `Imported ${original} as ${target}. Complex layouts may change.`)}
    </span>
    {canSave && <Button data-testid="taoffice-craft-save-conversion" busy={busy}
      onClick={(event) => { void save(event.currentTarget); }}>
      {busy ? label("正在保存副本…", "Saving copy…") : label(`保存 ${target} 副本…`, `Save ${target} copy…`)}
    </Button>}
    {phase === "saved" && <span data-testid="taoffice-craft-conversion-output" role="status">
      {label(`已保存副本 ${outputName}`, `Saved copy ${outputName}`)}
    </span>}
    {phase === "error" && <span data-testid="taoffice-craft-status" role="alert">
      {label("保存副本失败，请重试。", "Could not save the copy. Try again.")} {message}
    </span>}
  </div>;
}
