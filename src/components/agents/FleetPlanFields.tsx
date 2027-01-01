import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { selectOnePath } from "../../lib/ipc/files";
import {
  canPlanInspection, inspectionAgent, inspectionPath, validInspectionBase,
} from "../../lib/orchestration/localInspectionPlan";
import {
  droppedFilePaths, isOsFileDrag, NATIVE_FILE_DROP_EVENT, preventDefaultForOsFileDrag, type NativeFileDropDetail,
} from "../../lib/osFileDrop";
import type { OrchestrationUiState } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useObservedOwner } from "./useObservedOwner";

function inspectionOwner(state: OrchestrationUiState) {
  const vault = useVaultStore.getState();
  if (!state.connected || !state.generation || !state.subscriptionId || typeof document === "undefined" || document.hidden
    || vault.state !== "unlocked" || vault.transitionPending || vault.requiresUnlock
    || !canPlanInspection(state.windowLabel, state.capabilities)) return null;
  // Every successful snapshot renews its ID. run.plan uses the desktop
  // principal, so only an interruption (observed above) ends continuity.
  return JSON.stringify([state.generation, vault.securityEpoch]);
}

// Do not convert a remote file URI or a URI carrying a query into a
// different local directory. Paths delivered by the native picker stay literal.
function directoryDrop(data: DataTransfer) {
  try {
    const list = data.getData?.("text/uri-list");
    if (list) {
      const sources = list.split(/\r?\n/).filter((line) => line.trim() && !line.startsWith("#"));
      if (sources.length !== 1) return [];
      const url = new URL(sources[0]);
      if (url.protocol !== "file:" || url.host || url.search || url.hash) return [];
    }
    return droppedFilePaths(data);
  } catch {
    return [];
  }
}

export function usePlanFields(lead: string, pinned: string | undefined, submitting: boolean) {
  const t = useT();
  const [projectId, setProjectId] = useState("");
  const [baseRef, setBaseRef] = useState("main");
  const projectHelp = useId();
  const baseHelp = useId();
  const input = useRef<HTMLInputElement>(null);
  const pending = useRef<symbol | null>(null);
  const returnFocus = useRef<HTMLButtonElement | null>(null);
  const [browsing, setBrowsing] = useState(false);
  const [failed, setFailed] = useState(false);
  const owner = useObservedOwner(inspectionAgent, inspectionOwner);
  const local = lead === inspectionAgent;
  const stale = local && (!owner.binding || pinned !== owner.binding);
  const canChoose = local && !stale && !submitting;
  const pathIssue = local && !stale ? inspectionPath(projectId) : undefined;
  const baseIssue = local && !stale && !validInspectionBase(baseRef);

  // A newly edited field or reselected agent wins over an open dialog.
  function cancelPicker() {
    returnFocus.current = null;
    pending.current = null;
    setBrowsing(false);
    setFailed(false);
  }

  useLayoutEffect(() => {
    cancelPicker();
    return () => { pending.current = null; };
  }, [canChoose, owner.binding]);

  useLayoutEffect(() => {
    if (browsing || !returnFocus.current) return;
    const trigger = returnFocus.current;
    returnFocus.current = null;
    if (canChoose && trigger.isConnected && document.activeElement === document.body) {
      trigger.focus({ preventScroll: true });
    }
  }, [browsing, canChoose]);

  function select(paths: string[]) {
    if (!canChoose || !owner.current()) return;
    const path = paths[0];
    // Never turn a picked directory into a different one by stripping
    // whitespace or letting a single-line input drop a line break.
    if (paths.length !== 1 || typeof path !== "string" || path.trim() !== path
      || /[\r\n]|\u0085$/.test(path) || inspectionPath(path)) {
      setFailed(true);
      return;
    }
    setFailed(false);
    setProjectId(path);
  }

  async function browse(trigger: HTMLButtonElement) {
    if (!canChoose || pending.current || !owner.current()) return;
    const ticket = Symbol();
    pending.current = ticket;
    setBrowsing(true);
    setFailed(false);
    const current = () => ticket === pending.current && owner.current();
    try {
      const path = await selectOnePath({ title: t("orchestration.localChoose"), directory: true });
      if (current() && path !== null) select([path]);
    } catch {
      if (current()) setFailed(true);
    } finally {
      if (current()) {
        pending.current = null;
        returnFocus.current = trigger;
        setBrowsing(false);
      }
    }
  }

  useEffect(() => {
    if (!canChoose || browsing) return;
    function drop(event: Event) {
      const detail = (event as CustomEvent<NativeFileDropDetail>).detail;
      if (!detail?.paths?.length || !input.current || pending.current
        || document.elementFromPoint(detail.clientX, detail.clientY) !== input.current) return;
      select(detail.paths);
    }
    window.addEventListener(NATIVE_FILE_DROP_EVENT, drop);
    return () => window.removeEventListener(NATIVE_FILE_DROP_EVENT, drop);
  }, [canChoose, browsing, owner.binding]);

  const inputs = <>
    <div className={local ? "min-w-0 sm:col-span-2" : "min-w-0"}>
      <label className="block mb-1 text-[var(--taomni-text-muted)]" htmlFor="fleet-run-project">
        {t("orchestration.newRunProject")}
      </label>
      <div className="flex items-center gap-1">
        <input
          ref={input}
          id="fleet-run-project"
          data-testid="fleet-new-run-project"
          value={projectId} readOnly={local && submitting}
          onChange={(e) => { cancelPicker(); setProjectId(e.target.value); }}
          placeholder={t("orchestration.newRunProjectPlaceholder")}
          autoComplete="off" spellCheck={false}
          aria-invalid={pathIssue ? true : undefined}
          aria-describedby={local && !stale ? projectHelp : undefined}
          className={local ? "taomni-input taomni-mono min-w-0 flex-1" : "taomni-input w-full"}
          onDragOver={local ? preventDefaultForOsFileDrag : undefined}
          onDrop={(event) => {
            if (!local || !isOsFileDrag(event.dataTransfer)) return;
            event.preventDefault();
            event.stopPropagation();
            if (canChoose && !pending.current) select(directoryDrop(event.dataTransfer));
          }}
        />
        {local && !stale && <Button data-testid="fleet-local-repo-browse" busy={browsing} disabled={submitting}
          onClick={(event) => void browse(event.currentTarget)}>{t("orchestration.importBrowse")}</Button>}
      </div>
      {local && !stale && <p id={projectHelp} role={failed ? "alert" : "status"}
        className={pathIssue || failed ? "text-[var(--taomni-danger-text)]" : "text-[var(--taomni-text-muted)]"}>
        {failed && t("orchestration.localChooseFailed")}
        {failed && pathIssue && " "}
        {pathIssue ? t(pathIssue) : !failed && t("orchestration.localChooseHint")}
      </p>}
    </div>
    <div className="min-w-0">
      <label className="block mb-1 text-[var(--taomni-text-muted)]" htmlFor="fleet-run-base">
        {t("orchestration.newRunBaseRef")}
      </label>
      <input
        id="fleet-run-base"
        data-testid="fleet-new-run-base"
        value={baseRef} readOnly={local && submitting}
        onChange={(e) => setBaseRef(e.target.value)}
        autoComplete="off" spellCheck={false}
        aria-invalid={baseIssue || undefined}
        aria-describedby={baseIssue ? baseHelp : undefined}
        className="taomni-input w-full"
      />
      {baseIssue && <p id={baseHelp} className="text-[var(--taomni-danger-text)]" role="status">
        {t("orchestration.localBaseInvalid")}
      </p>}
    </div>
  </>;
  return {
    projectId, baseRef, inputs, stale, cancelPicker, binding: owner.binding ?? undefined,
    valid: !local || (!stale && !pathIssue && !baseIssue && !browsing),
    current: () => !local || (!stale && !pending.current && owner.current()),
    notice: stale && <p role="alert" className="text-[var(--taomni-danger-text)]">
      {t(owner.binding ? "orchestration.localReselect" : "orchestration.localUnavailable")}
    </p>,
  };
}
