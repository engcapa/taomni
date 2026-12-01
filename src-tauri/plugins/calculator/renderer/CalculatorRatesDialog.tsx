import { useState, type ComponentType } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import type { CalculatorApi } from "./calculatorApi";
import type { Translate } from "./CalculatorKeypad";
import type { useRateUpdates } from "./useRateUpdates";

type NetworkPanel = ComponentType<{
  invoke: CalculatorApi["invoke"];
  busy: boolean;
  onReady: (ready: boolean) => void;
}>;

function useNetworkPanel() {
  const host = (globalThis as typeof globalThis & {
    __taomniHost?: { ui: { ReferenceRateNetworkSettings?: NetworkPanel } };
  }).__taomniHost;
  return host?.ui.ReferenceRateNetworkSettings;
}

export function CalculatorRatesDialog({ api, rates, t, onClose }: {
  api: CalculatorApi;
  rates: ReturnType<typeof useRateUpdates>;
  t: Translate;
  onClose: () => void;
}) {
  const [ready, setReady] = useState(false);
  const NetworkPanel = useNetworkPanel();
  const { snapshot, progress, busy, acting, error, run } = rates;
  const canUpdate = Boolean(api.calculatorRateUpdates && NetworkPanel);
  const phase = progress?.phase;
  const total = progress?.total;
  const knownTotal = typeof total === "number" && total > 0;
  const interrupted = phase === "failed" || phase === "cancelled";
  const labels = {
    connecting: t("Connecting to the ECB", "正在连接欧洲央行"),
    downloading: t("Downloading exchange rates", "正在下载汇率"),
    verifying: t("Verifying exchange rates", "正在验证汇率"),
    completed: t("Exchange rates updated", "汇率已更新"),
    cancelled: t("Update cancelled", "已取消更新"),
    failed: t("Exchange rates could not be updated", "无法更新汇率"),
  };

  return <Modal title={t("Exchange rates", "汇率")} testId="calculator-rate-dialog"
    closeLabel={t("Close", "关闭")} initialFocus='[data-testid="calculator-close-rates"]' onCancel={onClose}
    footer={<>
      <Button data-testid="calculator-close-rates" onClick={onClose}>{t("Close", "关闭")}</Button>
      {canUpdate && (busy
        ? <Button data-testid="calculator-rate-cancel" disabled={acting} onClick={() => { void run("cancel"); }}>
          {t("Cancel update", "取消更新")}
        </Button>
        : <Button variant="primary" data-testid="calculator-rate-refresh" disabled={!ready || acting} onClick={() => { void run("start"); }}>
          {interrupted ? t("Retry update", "重试更新") : t("Update rates", "更新汇率")}
        </Button>)}
    </>}>
    <p>{t("European Central Bank reference rates", "欧洲中央银行参考汇率")}</p>
    <p>{snapshot.date} · {Object.keys(snapshot.rates).length} {t("currencies", "种货币")}</p>
    {canUpdate && NetworkPanel && <NetworkPanel invoke={api.invoke} busy={busy || acting} onReady={setReady} />}
    {phase && <div className="space-y-1" data-testid="calculator-rate-progress" data-phase={phase}
      data-downloaded={progress.downloaded}>
      <p role="status">{labels[phase]}</p>
      {busy && <progress aria-label={labels[phase]} max={knownTotal ? total : undefined}
        value={knownTotal ? progress.downloaded : undefined} className="w-full" />}
      {progress.downloaded > 0 && <p>{knownTotal
        ? `${progress.downloaded} / ${total} B · ${Math.floor(progress.downloaded * 100 / total)}%`
        : `${progress.downloaded} B`}</p>}
      {interrupted && <p>{t(
        "Retry continues the previous transfer when available. If the source changed or cannot resume, download starts from zero.",
        "重试时会尽量继续上次传输。源文件已变更或无法续传时，从零开始下载。",
      )}</p>}
    </div>}
    {(error || progress?.error) && <p role="alert" className="calculator-error" data-testid="calculator-rate-error">
      {t("Check the proxy or connection, then retry. Using the last verified rates.", "请检查代理或网络后重试。当前使用上次验证的汇率。")}
      {" "}{error || progress?.error}
    </p>}
  </Modal>;
}
