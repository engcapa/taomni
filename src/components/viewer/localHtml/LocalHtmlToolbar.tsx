import type { KeyboardEvent } from "react";
import {
  ArrowLeft, ArrowRight, Bug, Code2, ExternalLink, FileCode2, Monitor, RefreshCw,
  ShieldCheck, Smartphone, Tablet, Undo2,
} from "lucide-react";
import { useT } from "../../../lib/i18n";
import { HTML_ZOOM_VALUES, type LocalHtmlDevice } from "../../../lib/openFile/localHtmlTransferState";

// A detached preview does not mount ViewerShell. Load its shared controls
// here so the toolbar, banners and editor have the same styles in either window.
import "../viewer.css";

function moveSelection(event: KeyboardEvent<HTMLDivElement>) {
  if (event.defaultPrevented || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229
    || event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
  const radios = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="radio"]:enabled'));
  const current = radios.findIndex((button) => button === event.target);
  if (current < 0) return;
  let next: number;
  switch (event.key) {
    case "ArrowRight":
    case "ArrowDown":
      next = (current + 1) % radios.length;
      break;
    case "ArrowLeft":
    case "ArrowUp":
      next = (current + radios.length - 1) % radios.length;
      break;
    case "Home":
      next = 0;
      break;
    case "End":
      next = radios.length - 1;
      break;
    default:
      return;
  }
  event.preventDefault();
  event.stopPropagation();
  if (next !== current) {
    radios[next].focus();
    radios[next].click();
  }
}

export interface LocalHtmlToolbarProps {
  path: string;
  address: string;
  source: string;
  readOnlyReason?: string;
  canBack: boolean;
  canForward: boolean;
  loading: boolean;
  busy: boolean;
  device: LocalHtmlDevice;
  zoom: number;
  split: boolean;
  showConsole: boolean;
  entryRoute: string;
  isEntryRoute: boolean;
  onBack: () => void;
  onForward: () => void;
  onReload: () => void;
  onReturnEntry: () => void;
  onDevice: (device: LocalHtmlDevice) => void;
  onZoom: (zoom: number) => void;
  onSplit: (split: boolean) => void;
  onToggleConsole: () => void;
  onSystemOpen: () => void;
  onWorkspaceOpen: () => void;
}

export function LocalHtmlToolbar(props: LocalHtmlToolbarProps) {
  const t = useT();
  const { device, zoom } = props;
  const readOnly = Boolean(props.readOnlyReason);
  const workspaceDisabledReason = readOnly ? t("html.readOnlyReason", { reason: props.readOnlyReason ?? "" }) : undefined;
  return (
    <div className="fv-bar html-toolbar" data-testid="html-toolbar">
      <button type="button" className="fv-icon-button" data-testid="html-back" aria-label={t("html.back")} title={t("html.back")} disabled={!props.canBack || props.loading} onClick={props.onBack}><ArrowLeft /></button>
      <button type="button" className="fv-icon-button" data-testid="html-forward" aria-label={t("html.forward")} title={t("html.forward")} disabled={!props.canForward || props.loading} onClick={props.onForward}><ArrowRight /></button>
      <button type="button" className="fv-icon-button" data-testid="html-refresh" aria-label={t("html.refresh")} title={t("html.refresh")} disabled={props.loading || props.busy} onClick={props.onReload}><RefreshCw /></button>
      <span className="html-local-badge" data-testid="html-local-badge" data-source={props.source} title={props.path}>
        <FileCode2 aria-hidden="true" />{t("html.localFileTag")}{readOnly ? ` · ${t("html.readOnly")}` : ""}
      </span>
      <div className="html-address">
        <span className="html-sandbox"><ShieldCheck />{t("html.sandbox")}</span>
        <input readOnly value={props.address} title={props.path} aria-label={t("html.addressLabel")} data-testid="html-address" />
        {!props.isEntryRoute && props.entryRoute ? (
          <button type="button" className="fv-icon-button html-entry-return" data-testid="html-return-entry" title={t("html.returnToEntry")} aria-label={t("html.returnToEntry")} onClick={props.onReturnEntry}><Undo2 /></button>
        ) : null}
      </div>
      <div className="fv-seg" role="radiogroup" onKeyDown={moveSelection} aria-label={t("html.device")}>
        {(["desktop", "tablet", "mobile"] as const).map((value, index) => {
          const title = [t("html.deviceDesktopHint"), t("html.deviceTablet"), t("html.deviceMobile")][index];
          const aria = [t("html.deviceDesktop"), t("html.deviceTablet"), t("html.deviceMobile")][index];
          return <button type="button" key={value} className={device === value ? "on" : ""} role="radio" aria-checked={device === value} tabIndex={device === value ? 0 : -1}
            data-testid={`html-device-${value}`} title={title} aria-label={aria} onClick={() => props.onDevice(value)}>
            {index === 0 ? <Monitor /> : index === 1 ? <Tablet /> : <Smartphone />}
          </button>;
        })}
      </div>
      <select className="html-zoom" data-testid="html-zoom" value={zoom} aria-label={t("html.zoom")} onChange={(event) => props.onZoom(Number(event.target.value))}>
        {HTML_ZOOM_VALUES.map((value) => <option key={value} value={value}>{value}%</option>)}
      </select>
      <div className="fv-seg" role="radiogroup" onKeyDown={moveSelection} aria-label={t("html.view")}>
        <button type="button" role="radio" className={!props.split ? "on" : ""} data-testid="html-mode-preview"
          aria-checked={!props.split} tabIndex={props.split ? -1 : 0} onClick={() => props.onSplit(false)}>
          {t("html.preview")}
        </button>
        <button type="button" role="radio" className={props.split ? "on" : ""} data-testid="html-mode-split"
          aria-checked={props.split} tabIndex={props.split ? 0 : -1} onClick={() => props.onSplit(true)}>
          {t("html.sourceSplit")}
        </button>
      </div>
      <button type="button" className={`fv-icon-button${props.showConsole ? " on" : ""}`} data-testid="html-console-toggle" title={t("html.console")} aria-label={t("html.console")} aria-pressed={props.showConsole} onClick={props.onToggleConsole}><Bug /></button>
      <button type="button" className="fv-icon-button" data-testid="html-system-open" title={t("html.openInSystem")} aria-label={t("html.openInSystem")} onClick={props.onSystemOpen}><ExternalLink /></button>
      <button type="button" className="fv-icon-button" data-testid="html-workspace-open" disabled={readOnly} title={workspaceDisabledReason ?? t("html.openInWorkspace")} aria-label={t("html.openInWorkspace")} onClick={props.onWorkspaceOpen}><Code2 /></button>
    </div>
  );
}
