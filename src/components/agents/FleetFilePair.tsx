import type { KeyboardEvent } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  checkFilePair, chooseFilePair, clearFilePair, filePairCapability, readFilePair, reviewFilePair,
  type Comparison, type FilePair, type PairReview,
} from "../../lib/orchestration/localFilePair";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useOwnerFileReview } from "./useOwnerFileReview";

interface Props { generation: string; disabled: boolean }
const notices = {
  cancelled: "orchestration.filePairCancelled",
  failed: "orchestration.filePairFailed",
  expired: "orchestration.filePairExpired",
} as const;
const flow = {
  capability: filePairCapability,
  choose: chooseFilePair,
  clear: clearFilePair,
  check: checkFilePair,
  review: reviewFilePair,
  read: readFilePair,
} as const;

export function FleetFilePair(props: Props) {
  const epoch = vault((s) => s.securityEpoch);
  const unlocked = vault((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending);
  const subscriptionId = fleet((s) => s.subscriptionId);
  const allowed = fleet((s) => s.windowLabel === "main" && s.generation === props.generation
    && s.connected && !s.loading && s.capabilities.includes(filePairCapability));
  if (!allowed || !unlocked || !subscriptionId) return null;
  return <Panel key={epoch + "/" + subscriptionId} {...props} epoch={epoch} subscriptionId={subscriptionId} />;
}

function Result({ comparison }: { comparison: Comparison }) {
  const t = useT();
  const { files, differenceBytes, larger, later } = comparison;
  const caption = t("orchestration.filePairCaption");
  return (
    <div className="space-y-2" data-testid="fleet-file-pair-result">
      <p role="status">{t("orchestration.filePairTemporary")}</p>
      <div role="region" tabIndex={0} aria-label={caption} className="select-text overflow-auto">
        <table className="w-full text-left text-xs" data-testid="fleet-file-pair-attributes">
          <caption className="py-1 text-left font-medium">{caption}</caption>
          <thead>
            <tr>
              <th scope="col" className="pe-2">{t("orchestration.filePairName")}</th>
              <th scope="col" className="pe-2">{t("orchestration.filePairBytes")}</th>
              <th scope="col">{t("orchestration.filePairModified")}</th>
            </tr>
          </thead>
          <tbody>
            {files.map((row) => (
              <tr key={row.name} className="border-t border-[var(--taomni-card-border)]">
                <th scope="row" className="break-all py-1 pe-2 font-normal"><bdi>{row.name}</bdi></th>
                <td dir="ltr" className="py-1 pe-2 tabular-nums">{row.sizeBytes}</td>
                <td dir="ltr" className="whitespace-nowrap py-1 tabular-nums">{new Date(row.modifiedAtMs).toISOString()}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <p className="break-all" data-testid="fleet-file-pair-difference">
        {larger === "equal" ? t("orchestration.filePairSameSize")
          : t("orchestration.filePairLarger", { name: files[larger === "first" ? 0 : 1].name, bytes: differenceBytes })}
      </p>
      <p className="break-all" data-testid="fleet-file-pair-later">
        {later === "equal" ? t("orchestration.filePairSameTime")
          : t("orchestration.filePairLater", { name: files[later === "first" ? 0 : 1].name })}
      </p>
    </div>
  );
}

function Panel(props: Props & { epoch: number; subscriptionId: string }) {
  const t = useT();
  const { stage, file, output, notice, open, action, stop, clear, choose, reset, review } =
    useOwnerFileReview<FilePair, PairReview, Comparison, []>(props, flow, () => undefined,
      (_item, decision, signal) => confirmAppDialog({
        title: t("orchestration.filePairConfirm"),
        message: t("orchestration.filePairDetails", { first: decision.names[0], second: decision.names[1] }),
        confirmLabel: t("orchestration.filePairAllow"),
        danger: true,
        signal,
      }));

  function keys(event: KeyboardEvent<HTMLButtonElement>) {
    if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229 || event.repeat) {
      if (event.key === "Escape" || event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        event.stopPropagation();
      }
    } else if (event.key === "Escape" && stage && stage !== "review") {
      event.preventDefault();
      event.stopPropagation();
      reset(stage === "visible" ? undefined : "cancelled");
    }
  }

  return (
    <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3">
      <h3 className="font-medium text-[var(--taomni-text)]">{t("orchestration.filePairTitle")}</h3>
      <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-file-pair-scope">
        {t("orchestration.filePairScope")}
      </p>
      <Button ref={open} data-testid="fleet-file-pair-choose" disabled={props.disabled || !!stage}
        onClick={() => void choose()} onKeyDown={keys}>
        {t("orchestration.filePairChoose")}
      </Button>
      {file ? (
        <ol className="list-inside list-decimal break-all" aria-label={t("orchestration.filePairChoice")}
          data-testid="fleet-file-pair-source">
          {file.names.map((name) => <li key={name}><bdi>{name}</bdi></li>)}
        </ol>
      ) : <p className="text-[var(--taomni-text-muted)]">{t("orchestration.filePairLimits")}</p>}
      <div className="flex flex-wrap items-center gap-2">
        {stage === "input" && <Button ref={action} data-testid="fleet-file-pair-review" disabled={props.disabled}
          onKeyDown={keys} onClick={() => void review()}>
          {t("orchestration.filePairReview")}
        </Button>}
        {stage && stage !== "visible" && <Button ref={stop} data-testid="fleet-file-pair-stop"
          onKeyDown={keys} onClick={() => reset("cancelled")}>
          {t("orchestration.workbookStop")}
        </Button>}
        {stage === "visible" && <Button ref={clear} data-testid="fleet-file-pair-clear"
          onKeyDown={keys} onClick={() => reset()}>
          {t("orchestration.filePairClear")}
        </Button>}
      </div>
      {(stage === "choosing" || stage === "checking" || stage === "reading") && (
        <p role="status" data-testid="fleet-file-pair-progress">
          {t(stage === "choosing" ? "orchestration.filePairChoosing" : "orchestration.filePairChecking")}
        </p>
      )}
      {notice && <p role={notice === "failed" ? "alert" : "status"} data-testid="fleet-file-pair-notice">{t(notices[notice])}</p>}
      {stage === "visible" && output && <Result comparison={output.cells} />}
    </section>
  );
}
