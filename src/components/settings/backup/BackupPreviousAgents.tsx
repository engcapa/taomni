import { useLayoutEffect, useReducer, useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import {
  inspectPreviousAgents, inspectRestoreParents, previousPageSize, type PreviousAgentCopy,
  type PreviousAgentHistory, type RestoreParentHistory,
} from "../../../lib/backupPreviousAgents";
import { getAppPlatform, isTauriRuntime } from "../../../lib/runtime";
import { currentWindowLabel } from "../../../lib/windowLabel";
import { useVaultStore } from "../../../stores/vaultStore";
import { Button } from "../../ui/Button";
import { BackupJournalGuide } from "./BackupJournalGuide";
import { BackupRestoreParents } from "./BackupRestoreParents";

function Preview({ selected }: { selected: PreviousAgentCopy }) {
  const t = useT();
  const changes = selected.changeDirectory || selected.changeFiles.length > 0;
  return (
    <div data-testid="backup-previous-detail" className="space-y-2 break-words text-xs">
      <p className="select-text break-all font-mono">{selected.id}</p>
      <p>{t("orchestration.previousDatabase", { bytes: selected.databaseBytes })}</p>
      <p className="select-text break-all">{t("orchestration.previousMembers", { files: selected.files.join(" · ") })}</p>
      <p role="status">{t(changes ? "orchestration.previousSharing" : "orchestration.previousPrivate")}</p>
      {selected.outerReadShared && (
        <p data-testid="backup-previous-outer" className="text-ui-warning">{t("orchestration.previousOuter")}</p>
      )}
      {changes && (
        <div data-testid="backup-previous-guide" className="space-y-2">
          {selected.changeDirectory && <p>{t("orchestration.previousDirectory")}</p>}
          {selected.changeFiles.length > 0 && (
            <p className="select-text break-all">{t("orchestration.previousFiles", { files: selected.changeFiles.join(" · ") })}</p>
          )}
          <p>{t("orchestration.previousOrigin")}</p>
          <p>{t("orchestration.previousOffline")}</p>
          <code data-testid="backup-previous-command" className="block select-text break-all">
            {"taomni-cli orchestration profile-privacy --agent-previous " + selected.id + ' --profile-dir "<data-directory>" --json'}
          </code>
          <p>{t("orchestration.previousApproval")}</p>
          <p>{t("orchestration.previousRestart")}</p>
        </div>
      )}
    </div>
  );
}

function History({ report }: { report: PreviousAgentHistory }) {
  const t = useT();
  const choice = useRef<HTMLSelectElement>(null);
  const [first, setFirst] = useState(0);
  const [selected, setSelected] = useState("");
  const total = report.copies.length;
  const entries = report.copies.slice(first, first + previousPageSize);
  const current = entries.find((entry) => entry.id === selected);
  const move = (to: number) => {
    setSelected("");
    setFirst(to);
    choice.current?.focus();
  };
  return (
    <div className="space-y-2">
      <p role="status" data-testid="backup-previous-summary">{t("orchestration.previousSummary", {
        count: total, empty: report.empty, blocked: report.blocked,
      })}</p>
      {report.blocked > 0 && <p className="text-ui-warning">{t("orchestration.previousBlocked")}</p>}
      {total > 0 && (
        <label className="block text-xs">{t("orchestration.previousSelect")}
          <select data-testid="backup-previous-choice" ref={choice} className="taomni-input w-full" value={selected}
            onChange={(event) => setSelected(event.target.value)}>
            <option value="">{t("orchestration.previousChoose")}</option>
            {entries.map((copy) => <option key={copy.id} value={copy.id}>
              {copy.id} · {t("orchestration.previousSize", { bytes: copy.databaseBytes })}
            </option>)}
          </select>
        </label>
      )}
      {total > previousPageSize && (
        <div className="flex flex-wrap items-center gap-2">
          <Button data-testid="backup-previous-back" disabled={!first} onClick={() => move(first - previousPageSize)}>
            {t("orchestration.previousBack")}
          </Button>
          <span data-testid="backup-previous-page" role="status">{t("orchestration.previousPage", {
            first: first + 1, last: first + entries.length, count: total,
          })}</span>
          <Button data-testid="backup-previous-next" disabled={first + entries.length >= total} onClick={() => move(first + previousPageSize)}>
            {t("orchestration.previousNext")}
          </Button>
        </div>
      )}
      {current && <Preview key={current.id} selected={current} />}
    </div>
  );
}

function Panel({ live }: { live: () => boolean }) {
  const t = useT();
  const action = useRef<HTMLButtonElement>(null);
  const parentAction = useRef<HTMLButtonElement>(null);
  const [parents, setParents] = useState(false);
  const request = useRef<AbortController | null>(null);
  const returnFocus = useRef(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [report, setReport] = useState<PreviousAgentHistory | RestoreParentHistory>();
  const active = busy || !!report || error;
  const unlocked = useVaultStore((state) => state.state === "unlocked");

  useLayoutEffect(() => () => {
    request.current?.abort();
    request.current = null;
  }, []);
  useLayoutEffect(() => {
    if (returnFocus.current && !active) {
      returnFocus.current = false;
      (parents ? parentAction : action).current?.focus();
    }
  }, [active, parents]);

  const clear = () => {
    request.current?.abort();
    request.current = null;
    returnFocus.current = true;
    setBusy(false);
    setReport(undefined);
    setError(false);
  };
  const inspect = async (mode: "previous" | "parents") => {
    if (request.current || !live()) return;
    const pending = new AbortController();
    request.current = pending;
    setParents(mode === "parents");
    setReport(undefined);
    setBusy(true);
    setError(false);
    try {
      const load = mode === "parents" ? inspectRestoreParents : inspectPreviousAgents;
      const result = await load(pending.signal);
      if (request.current === pending && live()) setReport(result);
    } catch {
      if (request.current === pending && live()) setError(true);
    } finally {
      if (request.current === pending) {
        request.current = null;
        setBusy(false);
      }
    }
  };

  return (
    <section data-testid="backup-previous-panel" className="space-y-3 rounded-lg border border-theme-border bg-theme-surface p-4 text-xs text-theme-text">
      <h4 className="text-sm font-medium">{t("orchestration.previousTitle")}</h4>
      <p className="text-theme-muted">{t("orchestration.previousScope")}</p>
      <p className="text-theme-muted">{t("orchestration.previousLimit")}</p>
      <p className="text-theme-muted">{t("orchestration.parentScope")}</p>
      <div className="flex flex-wrap items-center gap-2">
        {active && <Button data-testid="backup-previous-clear" onClick={clear}>
          {t(busy ? "orchestration.previousCancel" : "orchestration.previousClear")}
        </Button>}
        <Button ref={action} data-testid="backup-previous-inspect" busy={busy && !parents}
          disabled={busy} onClick={() => void inspect("previous")}>
          {t("orchestration.previousInspect")}
        </Button>
        <Button ref={parentAction} data-testid="backup-parent-inspect" busy={busy && parents}
          disabled={busy} onClick={() => void inspect("parents")}>
          {t("orchestration.parentInspect")}
        </Button>
      </div>
      {!active && unlocked && <BackupJournalGuide />}
      {busy && <p role="status">{t("orchestration.previousBusy")}</p>}
      {error && parents && <p role="alert" data-testid="backup-parent-failed" className="text-ui-danger">{t("orchestration.parentFailed")}</p>}
      {error && !parents && <p role="alert" data-testid="backup-previous-failed" className="text-ui-danger">{t("orchestration.previousFailed")}</p>}
      {report?.scope === "agent-previous-list" && <History key={report.requestId} report={report} />}
      {report?.scope === "agent-restore-parent-list" && <BackupRestoreParents key={report.requestId} report={report} />}
    </section>
  );
}

function restoreOwner() {
  const user = useVaultStore.getState();
  if (user.state === "locked" || user.transitionPending || user.requiresUnlock
    || typeof document === "undefined" || document.hidden || currentWindowLabel() !== "main"
    || (isTauriRuntime() && getAppPlatform() !== "windows")) return null;
  return JSON.stringify([user.state, user.securityEpoch]);
}

export function BackupPreviousAgents() {
  const serial = useRef(0);
  const [, redraw] = useReducer((revision: number) => revision + 1, 0);
  const owner = restoreOwner();
  const revision = serial.current;
  useLayoutEffect(() => {
    // Observe transitions before React batches them. Even a brief interruption
    // must retire both the visible templates and the original read controller.
    let prior = owner;
    const changed = () => {
      const next = restoreOwner();
      if (next === prior) return;
      prior = next;
      serial.current++;
      redraw();
    };
    const stop = useVaultStore.subscribe(changed);
    document.addEventListener("visibilitychange", changed);
    changed();
    return () => {
      stop();
      document.removeEventListener("visibilitychange", changed);
    };
  }, [owner]);
  if (!owner) return null;
  return <Panel key={revision} live={() => serial.current === revision && restoreOwner() === owner} />;
}
