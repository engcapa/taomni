import { ArrowUpRight, BookMarked, Clock3, Globe, Star, Trash2, VenetianMask, X } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import type { Panel } from "./control";
import type { Tab } from "./TabStrip";

type Sites = {
  panel: Panel;
  open: (url: string) => void;
};

function bookmarkLabel(title: string, url: string) {
  try {
    const address = new URL(url);
    const automatic = !title || title === url || title.replace(/\/$/, "") === address.origin;
    if (!automatic) return { name: title, detail: address.host };
    const path = address.pathname + address.search + address.hash;
    return { name: address.host, detail: path === "/" ? "" : path };
  } catch {
    return { name: title || url, detail: "" };
  }
}

function Bookmarks({ panel: { t, identity, save, busy }, open }: Sites) {
  if (!identity.bookmarks.length) return <p className="tb-empty">
    {t("Use the star in the address bar to save a page here.", "点击地址栏的星标，把网页收藏到这里。")}
  </p>;
  return <ul className="tb-sites">
    {identity.bookmarks.map(({ title, url }) => {
      const { name, detail } = bookmarkLabel(title, url);
      return <li key={url}>
        <Button variant="ghost" disabled={!identity.enabled || busy} data-taomni-tooltip={url}
          onClick={() => open(url)}><Star size={14} aria-hidden="true" />
          <bdi>{name}</bdi>
          {detail && <span dir="ltr">{detail}</span>}
        </Button>
        <IconButton label={t("Remove bookmark", "移除书签") + " · " + url}
          disabled={busy} className="tb-remove" onClick={() => void save({ action: "unbookmark", url })}>
          <X size={14} />
        </IconButton>
      </li>;
    })}
  </ul>;
}

export function BookmarkDialog({ panel, open, close, anchor }: Sites & {
  close: () => void; anchor: HTMLElement;
}) {
  const { t, identity } = panel;
  return <Modal title={t("Bookmarks", "书签") + " · " + identity.name} testId="bv2-bookmark-dialog"
    initialFocus=".tb-sites button:enabled, [data-testid=bv2-bookmark-close]" returnFocus={anchor}
    onCancel={close} footer={<Button data-testid="bv2-bookmark-close" onClick={close}>{t("Close", "关闭")}</Button>}>
    <Bookmarks panel={panel} open={(url) => { close(); open(url); }} />
  </Modal>;
}

export function BrowserHome({ panel, current, recent, clear, open, focus }: Sites & {
  current: Tab; recent: string[]; clear: () => void; focus: () => void;
}) {
  const { t, identity } = panel;
  const { ephemeral, preview } = current;
  const resume = !ephemeral && identity.enabled
    ? panel.state.networkStatus?.identities[identity.id]?.resume : undefined;
  return <div className="tb-home taomni-scroll-y" data-testid="bv2-home">
    <div className="tb-start">
      <div className="tb-welcome">
        <div className="tb-mark">{ephemeral ? <VenetianMask size={20} /> : <Globe size={20} />}</div>
        <div>
          <h2>{ephemeral ? t("Private tab", "无痕标签页") : t("New tab", "新标签页")}</h2>
          <p>{ephemeral ? t("Direct connection. No history or bookmarks in this tab.", "此标签页使用直连，不记录历史或书签。")
            : t("Search or enter a website in the address bar.", "在地址栏搜索或输入网址。")}</p>
        </div>
      </div>
      {!identity.enabled && <p role="status">{t("This identity is disabled. Choose an enabled identity.",
        "此身份已停用，请选择已启用的身份。")}</p>}
      {resume?.failed && <p role="alert">{t("Could not save or read the previous session. Check local storage.",
        "无法读写上次会话，请检查本机存储。")}</p>}
      {resume && !resume.failed && <div className="tb-preview" data-testid="bv2-resume">
        <Clock3 size={14} aria-hidden="true" />
        <div><span>{t("Previous session", "上次会话")}</span><bdi dir="ltr">{resume.address}</bdi></div>
        <Button variant="primary" disabled={panel.busy} data-testid="bv2-resume-open"
          onClick={() => open(resume.address)}>{t("Reopen", "重新打开")}</Button>
        <Button disabled={panel.busy} data-testid="bv2-resume-forget" onClick={() =>
          void panel.save({ action: "discardRecovery", id: resume.id })}>{t("Forget", "移除")}</Button>
      </div>}
      {preview && <div className="tb-preview" data-testid="bv2-destination">
        <Globe size={14} aria-hidden="true" />
        <div><span>{t("Destination preview", "目标预览")}</span>
          <bdi dir="ltr">{preview.origin}</bdi></div>
        <Button variant="ghost" onClick={focus}>{t("Edit address", "编辑网址")}</Button>
      </div>}
      {!ephemeral && <div className="tb-columns">
        <div>
          <h3><BookMarked size={14} aria-hidden="true" />{t("Bookmarks", "书签")}</h3>
          <Bookmarks panel={panel} open={open} />
        </div>
        <div data-testid="bv2-recent">
          <h3><Clock3 size={14} aria-hidden="true" />{t("Recently visited", "最近访问")}
            {recent.length > 0 && <IconButton label={t("Clear recent sites", "清空最近访问")} onClick={clear}>
              <Trash2 size={14} />
            </IconButton>}
          </h3>
          {!recent.length && <p className="tb-empty">
            {t("Sites you visit in this session will appear here.", "本次浏览中访问过的网站会显示在这里。")}
          </p>}
          <ul className="tb-sites">
            {recent.map((origin) => <li key={origin}>
              <Button variant="ghost" data-taomni-tooltip={origin} disabled={!identity.enabled}
                onClick={() => open(origin)}>
                <Globe size={14} aria-hidden="true" />
                <bdi dir="ltr">{origin.replace(/^https?:\/\//, "")}</bdi>
                <ArrowUpRight size={14} aria-hidden="true" />
              </Button>
            </li>)}
          </ul>
        </div>
      </div>}
    </div>
  </div>;
}
