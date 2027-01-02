import {
  ArrowLeft, ArrowRight, BookMarked, Download, Globe, MoreHorizontal, RefreshCw, Search,
  Star, UserRound, VenetianMask, X,
} from "lucide-react";
import type { RefObject } from "react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import { ModuleActionMenu, type ModuleMenuItem } from "../../../crates/taomni-plugin-api/frontend/ui/ModuleActionMenu";
import { ThemedSelect } from "../../../crates/taomni-plugin-api/frontend/ui/ThemedSelect";
import type { Panel } from "./control";
import { toolItems, type ToolDispatch } from "./pageTools";
import type { Tab } from "./TabStrip";

export function IdentityPicker({ t, identity, state, busy, choose }: Panel) {
  return <div className="tb-identity">
    <UserRound size={14} aria-hidden="true" />
    <ThemedSelect label={t("Identity", "身份")} testId="bv2-identity" disabled={busy}
      options={state.settings.profile.identities.map((i) => ({
        value: i.id, label: i.name + (i.enabled ? "" : t(" (disabled)", "（已停用）")),
      }))} value={identity.id} onChange={choose} />
  </div>;
}

function provider(template: string) {
  try {
    const host = new URL(template).hostname.replace(/^www\./, "");
    return host === "bing.com" || host === "cn.bing.com" ? "Bing" : host;
  } catch {
    return "";
  }
}

type Props = {
  current: Tab;
  dispatch: ToolDispatch;
  field: RefObject<HTMLInputElement | null>;
  resolving: boolean;
  ready: boolean;
  bookmarked: boolean;
  openSettings: (section: string) => void;
  toggleBookmark: () => void;
  showBookmarks: () => void;
  edit: (draft: string) => void;
  go: () => void;
  restore?: () => void;
  cancel: () => void;
  find: () => void;
  pin: () => void;
  close: () => void;
  panel: Panel;
  drafts?: { single: boolean; group: boolean; move: (group: boolean) => Promise<void> };
};

export function NavigationBar({ panel, current, dispatch, field, ready, bookmarked, resolving, openSettings,
  toggleBookmark, showBookmarks, edit, go, cancel, find, pin, close, drafts, restore }: Props) {
  const { t, identity } = panel;
  const { status, port, preview, ephemeral } = current;
  const stop = resolving || !!status?.loading;
  const navigate = () => resolving ? cancel() : port?.command(stop ? "stop" : "reload");
  const downloads = () => openSettings("browser-downloads");
  const bookLabel = bookmarked ? t("Remove bookmark", "移除书签") : t("Bookmark this page", "添加书签");
  const search = provider(identity.preferences.search);
  const source = status?.origin;
  const showSource = source && (current.editing || !(
    current.draft === source || current.draft.startsWith(source.replace(/\/$/, "") + "/")
  ));
  const AddressIcon = ephemeral ? VenetianMask : port || preview ? Globe : Search;
  const options: ModuleMenuItem[] = [
    { label: current.pinned ? t("Unpin tab", "取消固定标签") : t("Pin tab", "固定标签"),
      testId: "bv2-pin", onClick: pin },
    ...(drafts ? [
      { label: t("Move draft to new window", "将地址草稿移到新窗口"), testId: "bv2-move-draft",
        disabled: !drafts.single, onClick: () => void drafts.move(false) },
      { label: t("Move all drafts to new window", "将全部地址草稿移到新窗口"), testId: "bv2-move-group",
        disabled: !drafts.group, onClick: () => void drafts.move(true) },
    ] : []),
    ...(port ? [{ label: t("Find in page", "页内查找"), testId: "bv2-find", onClick: find }] : []),
    ...toolItems(port ? current.tools : undefined, dispatch, t),
    ...(!ephemeral ? [
      ...(status?.address || preview ? [{ label: bookLabel, onClick: toggleBookmark }] : []),
      { label: t("Bookmarks", "书签"), onClick: showBookmarks },
    ] : []),
    { label: t("Downloads", "下载"), onClick: downloads },
    { label: t("Network proxy", "网络代理"), testId: "bv2-open-network", onClick: () => openSettings("browser-network") },
    { label: t("Browser settings", "浏览器设置"), testId: "bv2-open-settings", onClick: () => openSettings("browser-search") },
    { label: t("Close tab", "关闭标签"), onClick: close },
  ];
  return <div className="tb-nav" data-testid="bv2-navigation">
    <IdentityPicker {...panel} />
    <div className="tb-travel">
      <IconButton label={t("Back", "后退")} data-testid="bv2-back" disabled={!status?.canBack || resolving}
        onClick={() => port?.command("back")}><ArrowLeft size={14} /></IconButton>
      <IconButton label={t("Forward", "前进")} data-testid="bv2-forward" disabled={!status?.canForward || resolving}
        onClick={() => port?.command("forward")}><ArrowRight size={14} /></IconButton>
      <IconButton label={stop ? t("Stop", "停止") : t("Reload", "刷新")} data-testid="bv2-reload"
        disabled={!port && !resolving} onClick={navigate}>{stop ? <X size={14} /> : <RefreshCw size={14} />}</IconButton>
    </div>
    <div className="tb-location" data-private={!!ephemeral}>
      <AddressIcon size={14} aria-hidden="true" />
      {showSource && <bdi className="tb-source" data-taomni-tooltip={source} dir="ltr">{source}</bdi>}
      <input ref={field} aria-label={t("Address or search", "地址或搜索词")} data-testid="bv2-address"
        autoComplete="off" spellCheck={false} maxLength={8192} value={current.draft} dir="ltr"
        disabled={!identity.enabled} placeholder={t("Search or enter address", "搜索或输入网址")}
        onChange={(event) => edit(event.target.value)}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.keyCode === 229) return;
          if (event.key === "Enter") { event.preventDefault(); go(); }
          if (event.key === "Escape" && resolving) { event.stopPropagation(); cancel(); }
          else if (event.key === "Escape" && current.editing && status?.address) {
            event.stopPropagation();
            restore?.();
          }
        }} />
      {!current.draft && !source && search && <span className="tb-provider" data-taomni-tooltip={search}>{search}</span>}
      {current.draft.trim() && !resolving && <IconButton
        label={ready ? t("Go", "访问") : t("Preview destination", "预览目标")}
        disabled={!identity.enabled} data-testid="bv2-resolve" onClick={go}><ArrowRight size={14} /></IconButton>}
      {!ephemeral && <IconButton className="tb-star" aria-pressed={bookmarked} label={bookLabel}
        disabled={!status?.address && !preview} onClick={toggleBookmark} data-testid="bv2-star">
        <Star size={14} fill={bookmarked ? "currentColor" : "none"} />
      </IconButton>}
    </div>
    <div className="tb-tools">
      {!ephemeral && <IconButton label={t("Bookmarks", "书签")} data-testid="bv2-bookmarks"
        onClick={showBookmarks}><BookMarked size={14} /></IconButton>}
      <IconButton label={t("Downloads", "下载")} data-testid="bv2-downloads" onClick={downloads}>
        <Download size={14} />
      </IconButton>
    </div>
    <ModuleActionMenu label={t("More browser actions", "更多浏览器操作")} closeLabel={t("Close", "关闭")}
      testId="bv2-more" items={options}><MoreHorizontal size={14} aria-hidden="true" /></ModuleActionMenu>
  </div>;
}
