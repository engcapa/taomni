import type { RefObject } from "react";
import { RefreshCw, ExternalLink, FolderOpen } from "lucide-react";
import { useT } from "../../../lib/i18n";
import type { LocalHtmlDevice } from "../../../lib/openFile/localHtmlTransferState";

export interface LocalHtmlStageProps {
  sessionVersion: number;
  src?: string;
  device: LocalHtmlDevice;
  zoom: number;
  stageWidth: number;
  stageRef: RefObject<HTMLDivElement | null>;
  iframeRef: RefObject<HTMLIFrameElement | null>;
  loading: boolean;
  frameLoading: boolean;
  error?: string;
  frameError?: string;
  onLoad: () => void;
  onFrameError: () => void;
  onRetry: () => void;
  onSystemOpen: () => void;
  onShowInExplorer: () => void;
}

export function LocalHtmlStage(props: LocalHtmlStageProps) {
  const t = useT();
  const { device, zoom, stageWidth } = props;
  const frameWidth = device === "mobile" ? 390 : device === "tablet" ? 768 : Math.max(1, stageWidth) * 100 / zoom;
  const desktopWidth = device === "desktop" && !stageWidth ? "100%" : frameWidth;
  const activeError = props.error || props.frameError;
  return (
    <div className="html-stage" data-testid="html-stage" data-device={device} ref={props.stageRef}>
      {props.src && !props.error && (
        <div className="html-page-shell" data-device={device} style={{ width: typeof desktopWidth === "number" ? desktopWidth * zoom / 100 : desktopWidth }}>
          <iframe
            key={props.sessionVersion}
            ref={props.iframeRef}
            className="html-frame"
            data-testid="html-frame"
            title={t("html.frameTitle")}
            src={props.src}
            sandbox="allow-scripts"
            referrerPolicy="no-referrer"
            allow="camera 'none'; microphone 'none'; geolocation 'none'; clipboard-read 'none'; clipboard-write 'none'; display-capture 'none'"
            style={{ width: desktopWidth, height: `${10000 / zoom}%`, transform: `scale(${zoom / 100})` }}
            onLoad={props.onLoad}
            onError={props.onFrameError}
          />
        </div>
      )}
      {(!activeError && (props.loading || !props.src || props.frameLoading)) && (
        <div className="html-loading" role="status">{t("html.loading")}</div>
      )}
      {activeError && (
        <div className="html-error" role="alert" data-testid="html-error">
          <h3>{t("html.errorTitle")}</h3>
          <p className="html-error-detail">{activeError}</p>
          <div>
            <button type="button" className="fv-button" data-testid="html-error-retry" onClick={props.onRetry}><RefreshCw />{t("html.retry")}</button>
            <button type="button" className="fv-button" data-testid="html-error-system" onClick={props.onSystemOpen}><ExternalLink />{t("html.systemApp")}</button>
            <button type="button" className="fv-button" data-testid="html-error-explorer" onClick={props.onShowInExplorer}><FolderOpen />{t("html.openInExplorer")}</button>
          </div>
        </div>
      )}
    </div>
  );
}
