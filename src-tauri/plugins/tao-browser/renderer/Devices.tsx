import { Camera, Mic, MonitorUp } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import type { Panel, Translate } from "./control";
import type { Device, MediaState, Reply, Track } from "./media";
import type { Tab } from "./TabStrip";

function label(device: Device, t: Translate) {
  return device === "camera" ? t("Camera", "摄像头") :
    device === "microphone" ? t("Microphone", "麦克风") : t("Screen sharing", "屏幕共享");
}

function Hosts({ item, t }: { item: Pick<Track, "origin" | "top">; t: Translate }) {
  return <span className="tb-device-origin">
    <bdi>{item.origin}</bdi>
    {item.origin !== item.top && <> · {t("Embedded by", "嵌入方")} <bdi>{item.top}</bdi></>}
  </span>;
}

function Prompt({ item, reply, t, privateTab }: { item: Track; reply: Reply; t: Translate; privateTab: boolean }) {
  const deny = () => reply(item, "deny");
  return <Modal role="alertdialog" title={label(item.device, t)} testId="bv2-media-prompt"
    initialFocus='[data-testid="bv2-media-deny"]' onCancel={deny}
    footer={<>
      <Button onClick={deny} data-testid="bv2-media-deny">{t("Deny", "拒绝")}</Button>
      <Button data-testid="bv2-media-block" onClick={() => reply(item, "block")}>
        {privateTab ? t("Block until this tab closes", "此标签关闭前阻止") : t("Always block", "始终阻止")}
      </Button>
      {item.device === "screen"
        ? <Button variant="danger" data-testid="bv2-media-share" onClick={() => reply(item, "shareDesktop")}>
          {t("Share all screens this time", "仅本次共享所有屏幕")}
        </Button>
        : <>
          <Button data-testid="bv2-media-session" onClick={() => reply(item, "allowSession")}>
            {t("Allow for this session", "本次会话允许")}
          </Button>
          <Button variant="primary" data-testid="bv2-media-once" onClick={() => reply(item, "allowOnce")}>
            {t("Allow once", "仅允许一次")}
          </Button>
        </>}
    </>}>
    <p><Hosts item={item} t={t} /></p>
    <p>{item.device === "screen" ? t(
      "This will share your entire desktop, including other windows, notifications and connected displays. System audio is excluded.",
      "将共享整个桌面，包括其他窗口、通知和连接的显示器。不会共享系统声音。")
      : item.device === "microphone" ? t("Allow this site to use your microphone?", "允许此站点使用你的麦克风吗？")
        : t("Allow this site to use your camera?", "允许此站点使用你的摄像头吗？")}</p>
    <p>{t("You can stop capture from the browser toolbar. Your system may ask for permission too.",
      "可以从浏览器工具栏停止采集。操作系统也可能请求授权。")}</p>
  </Modal>;
}

export function activeTrack(track: Track) {
  return track.phase === "active" || track.phase === "sharedVideo" || track.phase === "starting" || track.phase === "stopping";
}

export function DeviceBar({ tabs, selected, t }: { tabs: Tab[]; selected: Tab; t: Translate }) {
  const item = selected.media?.tracks.find((it) => it.phase === "ask");
  const message: MediaState["issue"] = selected.media?.issue;
  const active = tabs.flatMap((tab) => (tab.media?.tracks ?? []).filter(activeTrack).map((track) => ({ tab, track })));
  if (!active.length && !item && !message) return null;
  return <>
    {item && selected.port?.media && <Prompt key={selected.id + "/" + item.request} item={item}
      reply={selected.port.media} t={t} privateTab={!!selected.ephemeral} />}
    {message && <div className="tb-notice" role="status" data-testid="bv2-media-result">{message === "unavailable"
      ? t("Capture did not start. Check devices and system privacy settings.", "未开始采集，请检查设备和系统隐私设置。")
      : message === "privacy" ? t(
        "Your operating system blocked capture. Review system privacy settings, then request access again.",
        "系统已阻止采集。请检查系统隐私设置，然后重新申请。")
      : message === "portal" ? t(
        "Screen sharing did not start. Check the Wayland screen picker and PipeWire, then try again.",
        "未能开始共享屏幕，请检查 Wayland 屏幕选择器和 PipeWire 后重试。")
      : message === "save" ? t("Blocked this time. Could not save the site rule.", "本次已阻止，未能保存站点规则。")
        : t("Capture blocked. Review site permissions in Privacy.", "已阻止采集，可在隐私设置中查看站点权限。")}</div>}
    {!!active.length && <div className="tb-devices" aria-live="polite">
      {active.map(({ tab, track }) => {
        const Icon = track.device === "camera" ? Camera : track.device === "microphone" ? Mic : MonitorUp;
        return <div key={tab.id + "/" + track.request} className="tb-device" data-testid="bv2-media-indicator"
          data-device={track.device} data-phase={track.phase}>
          <Icon size={14} aria-hidden="true" />
          <strong>{label(track.device, t)}</strong>
          <span>{track.phase === "active" ? t("In use", "使用中")
            : track.phase === "sharedVideo" ? t("Video in use · source unconfirmed", "视频使用中，无法区分来源")
            : track.phase === "stopping" ? t("Stopping…", "正在停止…") : t("Starting…", "正在启动…")}</span>
          <Hosts item={track} t={t} />
          <Button data-testid={"bv2-stop-" + track.device} disabled={track.phase === "stopping"}
            onClick={() => tab.port?.media?.(track, "revoke")}>{t("Stop", "停止采集")}</Button>
        </div>;
      })}
    </div>}
  </>;
}

export function SiteDenials({ state, identity, save, busy, t }: Panel) {
  const rules = state.networkStatus?.identities[identity.id]?.denials;
  return <>
    <h3>{t("Blocked site permissions", "已阻止的站点权限")}</h3>
    <p>{t("Camera, microphone and screen sharing are separate. Clearing a block lets the site ask again.",
      "摄像头、麦克风和屏幕共享分别授权。清除阻止后，站点需要重新申请。")}</p>
    {rules === null && <p role="alert">{t("Site rules could not be verified. Device access is blocked.",
      "站点规则无法验证，已禁止设备访问。")}</p>}
    {rules?.length === 0 && <p>{t("No blocked sites for this identity.", "当前身份没有已阻止的站点。")}</p>}
    {rules?.map((rule) => <div key={rule.id} className="tb-row" data-testid="bv2-site-rule">
      <strong>{label(rule.device, t)}</strong>
      <Hosts item={rule} t={t} />
      <Button disabled={busy} data-testid="bv2-site-clear" onClick={() => void save({ action: "forgetDenial", id: rule.id })}>
        {t("Clear block", "清除阻止")}
      </Button>
    </div>)}
  </>;
}
