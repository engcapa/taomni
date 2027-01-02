import { CodeXml, Copy, Search, WrapText, X } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import type { Translate } from "./control";
import type { SourceAction } from "./pageTools";
import type { Tab } from "./TabStrip";

export function readerStatus(tab: Tab, parent?: Tab) {
  const binding = tab.source;
  if (!binding || !parent?.port) return 19;
  const tools = parent.tools;
  if (tools?.document && binding.document !== tools.document) return 19;
  return tools?.reader?.document === binding.document ? tools.reader.code : 9;
}

export function sourceReady(code: number) {
  return code === 10 || code === 11;
}

function explanation(code: number, t: Translate) {
  switch (code) {
    case 9: return t("Reading page source…", "正在读取源码…");
    case 6:
    case 19: return t("The document changed or closed. Reopen source from the page.",
      "文档已变化或关闭。请从原网页重新打开源码。");
    case 7: return t("The reader is busy. Try again shortly.", "阅读器忙，请稍后重试。");
    case 12: return t("The response was not retained. You can request a document snapshot.",
      "未保留本次响应。可手动读取当前文档快照。");
    case 13: return t("The source exceeds the reader’s size or line limit.", "源码超出阅读器的大小或行数限制。");
    case 14: return t("The full response is unavailable. Try again after loading finishes.",
      "尚未取得完整响应。请在加载完成后重试。");
    case 15: return t("Cannot determine the document encoding.", "无法确定文档编码。");
    case 16: return t("This document type is unsupported.", "不支持此文档类型。");
    case 17: return t("The document is empty.", "文档内容为空。");
    case 18: return t("The reader timed out. Try again.", "读取超时，请重试。");
    default: return t("Could not read the document. Try again.", "读取文档失败，请重试。");
  }
}

export function SourceTab({ source, code, privateTab, t, find, close, command }: {
  source: NonNullable<Tab["source"]>;
  code: number;
  privateTab: boolean;
  t: Translate;
  find: () => void;
  close: () => void;
  command: (action: SourceAction) => void;
}) {
  const ready = sourceReady(code);
  const stale = code === 6 || code === 19;
  const disabled = stale || code === 9;
  const snapshot = code === 11 || (code !== 10 && source.snapshot);
  const dismiss = code === 9 ? t("Cancel reading", "取消读取") : t("Close source", "关闭源码");
  return <div data-testid="bv2-source-tab" data-source-state={code} aria-busy={code === 9}>
    <div className="tb-reader">
      <CodeXml size={16} aria-hidden="true" />
      {privateTab && <span>{t("Private", "无痕")}</span>}
      <bdi dir="ltr" data-taomni-tooltip={source.origin}>{source.origin}</bdi>
      {ready && <span>text/html</span>}
      <Button variant="ghost" data-testid="bv2-original" aria-pressed={!snapshot} disabled={disabled}
        onClick={() => command("original")}>{t("Original response", "原始响应")}</Button>
      <Button variant="ghost" data-testid="bv2-snapshot" aria-pressed={snapshot} disabled={disabled}
        onClick={() => command("snapshot")}>{t("Current snapshot", "当前文档快照")}</Button>
      <IconButton label={t("Find in source", "源码查找")} data-testid="bv2-source-find" disabled={!ready}
        onClick={find}><Search size={14} /></IconButton>
      <IconButton label={t("Wrap lines", "自动换行")} aria-pressed={source.wrap}
        data-testid="bv2-source-wrap" disabled={!ready}
        onClick={() => command(source.wrap ? "unwrap" : "wrap")}><WrapText size={14} /></IconButton>
      <IconButton label={t("Copy selection", "复制所选内容")} data-testid="bv2-source-copy" disabled={!ready}
        onClick={() => command("copy")}><Copy size={14} /></IconButton>
      <IconButton label={dismiss} data-testid="bv2-source-close" onClick={close}><X size={14} /></IconButton>
    </div>
    {ready ? <div className="tb-notice" role="status">
      {snapshot ? t("Current document snapshot · Scripts may have changed it", "当前文档快照 · 可能已由脚本修改")
        : t("Original response · Before scripts ran", "原始响应 · 脚本执行前")}
    </div> : <div className="tb-notice" role={code === 9 ? "status" : "alert"}>
      {explanation(code, t)}
      {!disabled && <Button data-testid="bv2-source-retry" onClick={() => command(snapshot ? "snapshot" : "original")}>
        {t("Retry", "重试")}
      </Button>}
    </div>}
  </div>;
}
