import { ChevronDown, ChevronUp, Replace, Search, X } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { DocumentTextInput } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentTextInput.jsx";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import { MAX_PARAGRAPH_LENGTH } from "./wordXml.js";
import styles from "./wordFind.css?inline";
import highlights from "./wordFindHighlight.css?inline";

const { React } = globalThis.__taomniHost;

export function wordFindGroup({ finder, platform, canEdit, enterEdit, label }) {
  const findLabel = label("查找", "Find");
  const replaceLabel = label("替换", "Replace");
  return {
    label: label("查找和替换", "Find and Replace"),
    content: <>
      <IconButton className="taomni-btn" data-testid="taoffice-word-find-open" label={findLabel}
        hint={findLabel + (platform === "macos" ? " (⌘F)" : " (Ctrl+F)")}
        aria-expanded={finder.open} onClick={(event) => finder.launch(event.currentTarget)}>
        <Search size={15} aria-hidden="true" />
      </IconButton>
      {canEdit && <IconButton className="taomni-btn" data-testid="taoffice-word-replace-open" label={replaceLabel}
        onClick={(event) => {
          enterEdit();
          finder.launch(event.currentTarget, true);
        }}>
        <Replace size={15} aria-hidden="true" />
      </IconButton>}
    </>,
  };
}

export function WordFind({ finder, editing, label }) {
  const queryLabel = label("在正文中查找", "Find in the document");
  const count = finder.hits ? (finder.index + 1) + "/" + finder.hits + (finder.truncated ? "+" : "")
    : label("无匹配", "No matches");
  const status = finder.pending ? label("正在查找…", "Searching…") : finder.query.trim() ? count : "";

  function keyboard(event) {
    if (event.nativeEvent.isComposing || event.keyCode === 229 || event.target !== finder.input.current
      || event.ctrlKey || event.metaKey || event.altKey) return;
    if (!["Enter", "ArrowUp", "ArrowDown"].includes(event.key)) return;
    event.preventDefault();
    finder.move(event.key === "ArrowUp" || (event.key === "Enter" && event.shiftKey) ? -1 : 1);
  }

  return <section ref={finder.panel} className="taoffice-word-find" role="search" aria-label={queryLabel}
    data-testid="taoffice-word-find" onKeyDown={keyboard}>
    <style>{styles + highlights}</style>
    <div className="taoffice-word-find-row">
      <DocumentTextInput ref={finder.input} type="text" inputMode="search" className="taomni-input"
        data-testid="taoffice-word-find-input" aria-label={queryLabel} placeholder={queryLabel}
        autoComplete="off" maxLength={512} value={finder.query} onEdit={finder.setSearch} />
      <span data-testid="taoffice-word-find-count" role="status" aria-live="polite">
        {status}
      </span>
      <IconButton className="taomni-btn" data-testid="taoffice-word-find-previous" label={label("上一个匹配", "Previous match")}
        disabled={finder.hits < 2} onClick={() => finder.move(-1)}><ChevronUp size={15} aria-hidden="true" /></IconButton>
      <IconButton className="taomni-btn" data-testid="taoffice-word-find-next" label={label("下一个匹配", "Next match")}
        disabled={finder.hits < 2} onClick={() => finder.move(1)}><ChevronDown size={15} aria-hidden="true" /></IconButton>
      {editing && <IconButton className="taomni-btn" data-testid="taoffice-word-find-toggle-replace"
        label={label("替换选项", "Replace options")} aria-expanded={finder.showReplace}
        onClick={finder.toggleReplace}><Replace size={15} aria-hidden="true" /></IconButton>}
      <IconButton className="taomni-btn" data-testid="taoffice-word-find-close" label={label("关闭查找栏", "Close Find")}
        onClick={finder.dismiss}><X size={15} aria-hidden="true" /></IconButton>
    </div>
    {finder.showReplace && <div className="taoffice-word-find-row">
      <DocumentTextInput type="text" className="taomni-input" data-testid="taoffice-word-replace-input"
        aria-label={label("替换为", "Replace with")} placeholder={label("替换为", "Replace with")}
        autoComplete="off" maxLength={MAX_PARAGRAPH_LENGTH} value={finder.replacement} onEdit={finder.setReplacement} />
      <Button data-testid="taoffice-word-replace-current" disabled={!finder.replaceCurrent}
        onClick={() => finder.replace(false)}>{label("替换", "Replace")}</Button>
      <Button data-testid="taoffice-word-replace-all" disabled={!finder.replaceAll}
        onClick={() => finder.replace(true)}>{label("全部替换", "Replace all")}</Button>
    </div>}
    {finder.showReplace && finder.truncated && <p role="status">
      {label("缩小查找范围后可全部替换。", "Refine the query to replace all matches.")}
    </p>}
    {finder.showReplace && finder.hits > 0 && !finder.replaceCurrent && <p role="status">
      {label("当前匹配位于只读段落。", "The current match is in a read-only paragraph.")}
    </p>}
    {finder.notice && <p data-testid="taoffice-word-find-feedback" role={finder.notice.alert ? "alert" : "status"}>
      {finder.notice.text}
    </p>}
  </section>;
}

export function WordFindText({ text, matches, selected }) {
  if (!matches?.length) return text;
  const parts = [];
  let from = 0;
  for (const match of matches) {
    if (from !== match.start) parts.push(text.slice(from, match.start));
    parts.push(<mark key={match.start} data-word-find-hit="" data-word-find-current={selected === match.index ? "" : undefined}>
      {text.slice(match.start, match.end)}
    </mark>);
    from = match.end;
  }
  parts.push(text.slice(from));
  return parts;
}
