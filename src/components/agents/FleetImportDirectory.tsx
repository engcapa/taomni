import { useEffect, useId, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { selectOnePath } from "../../lib/ipc/files";
import { verifyDirectory } from "../../lib/orchestration/usageImport";
import {
  droppedFilePaths, NATIVE_FILE_DROP_EVENT, preventDefaultForOsFileDrag, type NativeFileDropDetail,
} from "../../lib/osFileDrop";
import { Button } from "../ui/Button";

interface Props {
  directory: string;
  update: (directory: string) => void;
  checked: (value: { directory: string; review: string } | undefined) => void;
  generation: string;
  windowLabel: string;
  currentOwner: () => boolean;
  blocked: boolean;
  enabled: boolean;
  attempt: number;
  submit: () => void;
}

export function FleetImportDirectory({
  directory, update, checked, generation, windowLabel, currentOwner, blocked, enabled, attempt, submit,
}: Props) {
  const t = useT();
  const help = useId();
  const input = useRef<HTMLInputElement>(null);
  const selection = useRef(0);
  const [browsing, setBrowsing] = useState(false);
  const [issue, setIssue] = useState(false);
  const [state, setState] = useState<"idle" | "pending" | "ready" | "invalid">("idle");

  useEffect(() => {
    checked(undefined);
    setState("idle");
    if (!enabled || !directory || blocked || browsing || !currentOwner() || issue) return;
    if (directory.trim() !== directory || directory.length > 8192) {
      setState("invalid");
      return;
    }
    let dropped = false;
    setState("pending");
    const timer = setTimeout(() => {
      if (!currentOwner()) return;
      void verifyDirectory(generation, windowLabel, directory).then((review) => {
        if (dropped || !currentOwner()) return;
        checked({ directory, review });
        setState("ready");
      }).catch(() => {
        if (!dropped && currentOwner()) setState("invalid");
      });
    }, 250);
    return () => { dropped = true; clearTimeout(timer); };
  }, [directory, enabled, blocked, browsing, currentOwner, generation, windowLabel, checked, attempt, issue]);

  useEffect(() => {
    selection.current++;
    setBrowsing(false);
    return () => { selection.current++; };
  }, [currentOwner, blocked, generation, windowLabel]);

  const readOnly = blocked || browsing;
  function select(paths: string[]) {
    if (readOnly || !currentOwner()) return;
    if (paths.length !== 1 || !paths[0]) {
      setIssue(true);
      update("");
      return;
    }
    setIssue(false);
    update(paths[0]);
  }

  useEffect(() => {
    if (!enabled || readOnly) return;
    function drop(event: Event) {
      const detail = (event as CustomEvent<NativeFileDropDetail>).detail;
      if (!detail?.paths?.length || document.elementFromPoint(detail.clientX, detail.clientY) !== input.current) return;
      select(detail.paths);
    }
    window.addEventListener(NATIVE_FILE_DROP_EVENT, drop);
    return () => window.removeEventListener(NATIVE_FILE_DROP_EVENT, drop);
  });

  async function browse() {
    if (readOnly || !currentOwner()) return;
    const current = ++selection.current;
    setBrowsing(true);
    setIssue(false);
    checked(undefined);
    try {
      const path = await selectOnePath({ title: t("orchestration.usageScanTitle"), directory: true });
      if (currentOwner() && current === selection.current && path) update(path);
    } catch {
      if (currentOwner() && current === selection.current) setIssue(true);
    } finally {
      if (currentOwner() && current === selection.current) {
        setBrowsing(false);
        input.current?.focus();
      }
    }
  }

  const invalid = state === "invalid" || issue;
  return <div className="space-y-1">
    <div className="flex items-center gap-2">
      <input ref={input} data-testid="fleet-settings-scan-dir" type="text" value={directory}
        readOnly={readOnly} autoComplete="off" spellCheck={false} maxLength={8192}
        onChange={(event) => { setIssue(false); update(event.target.value); }}
        onKeyDown={(event) => {
          if (event.key !== "Enter" || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
          event.preventDefault();
          event.stopPropagation();
          if (!readOnly && !invalid) submit();
        }}
        onDragOver={preventDefaultForOsFileDrag}
        onDrop={(event) => {
          if (!enabled) return;
          event.preventDefault();
          event.stopPropagation();
          select(droppedFilePaths(event.dataTransfer));
        }}
        placeholder={t("orchestration.usageScanPathPlaceholder")} aria-invalid={invalid}
        aria-label={t("orchestration.usageScanTitle")} aria-describedby={enabled ? help : undefined}
        className="taomni-input taomni-mono min-w-0 flex-1" />
      {enabled && <Button data-testid="fleet-settings-scan-browse" busy={browsing} disabled={blocked}
        onClick={() => void browse()}>{t("orchestration.importBrowse")}</Button>}
    </div>
    {enabled && <p id={help} data-testid="fleet-settings-scan-directory-state" role={invalid ? "alert" : "status"}
      className={invalid ? "text-[var(--taomni-danger-text)]" : "text-[var(--taomni-text-muted)]"}>
      {t(invalid ? "orchestration.importInvalid" : state === "pending" ? "orchestration.importPending"
        : state === "ready" ? "orchestration.importDirectoryReady" : "orchestration.importDirectoryHint")}
    </p>}
  </div>;
}
