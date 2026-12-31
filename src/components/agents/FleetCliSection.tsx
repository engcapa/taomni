import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { FleetCliArtifact, type CliArtifact, type CliComparison, validCliArtifact } from "./FleetCliArtifact";
import { artifactRelease, FleetCliCompatibility } from "./FleetCliCompatibility";
import { FleetCliHistory } from "./FleetCliHistory";
import { Button } from "../ui/Button";

const labels = {
  installed: "cliInstalled", stale: "cliStale", available: "cliAvailable",
  missing: "cliMissing", foreign: "cliForeign", temporary: "cliTemporary",
} as const;
const issues = {
  macFile: "cliMacFile",
  windowsFile: "cliWindowsFile",
  noExec: "cliNoExec",
  access: "cliPermission",
  unsafe: "cliProtection",
  changed: "cliReplaced",
  unknown: "cliUnverified",
} as const;

type Review = {
  compatibility?: unknown;
  artifact?: CliArtifact;
  executionIssue?: keyof typeof issues;
  path: string | null;
  shim: string;
  state: keyof typeof labels;
  revision: string;
};
type Action = "inspect" | "install" | "remove" | "copy" | "fingerprint";

function valid(value: Review, action: Action): boolean {
  return !!value && typeof value.state === "string" && Object.hasOwn(labels, value.state)
    && (value.executionIssue === undefined || (
      typeof value.executionIssue === "string" && Object.hasOwn(issues, value.executionIssue)
      && value.path === null && value.compatibility == null
      && ["missing", "stale", "foreign"].includes(value.state)
    ))
    && typeof value.shim === "string" && !!value.shim
    && typeof value.revision === "string" && /^[a-f0-9]{64}$/.test(value.revision)
    && ((typeof value.path === "string" && !!value.path)
      || (value.path === null && ["missing", "foreign", "stale"].includes(value.state)))
    && (action === "fingerprint" ? validCliArtifact(value.artifact) : value.artifact === undefined)
    && (action !== "install" || value.state === "installed")
    && (action !== "remove" || ["missing", "temporary", "available"].includes(value.state));
}

export function FleetCliSection({ generation, disabled }: { generation: string; disabled: boolean }) {
  const t = useT();
  const [review, setReview] = useState<Review>();
  const [consent, setConsent] = useState(false);
  const [comparison, setComparison] = useState<CliComparison>();
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState<Action>();
  const pending = useRef(false);
  const live = useRef(false);
  useEffect(() => {
    live.current = true;
    return () => { live.current = false; };
  }, []);
  const change = review?.state === "available" ? "install"
    : review?.state === "installed" || review?.state === "stale" ? "remove" : null;

  const release = review && artifactRelease(review.compatibility, review.path);
  const mismatch = comparison === "different" && change === "install";
  async function execute(action: Action, expected = "") {
    const sameView = () => {
      const current = useOrchestrationStore.getState();
      return live.current && current.generation === generation && current.connected && current.windowLabel === "main";
    };
    if (disabled || pending.current || !sameView()) return;
    if (action === "copy" && !review?.path) return;
    if (action === "fingerprint" && !release) return;
    if ((action === "install" || action === "remove") && (action !== change || !consent || mismatch)) return;
    if (action !== "copy") setComparison(undefined);
    pending.current = true;
    setBusy(action);
    setNote("");
    setConsent(false);
    try {
      if (action === "copy" && review?.path) {
        await navigator.clipboard.writeText(review.path);
        if (sameView()) setNote(t("orchestration.cliCopied"));
        return;
      }
      const data = await invoke<Review>("orchestration_cli", {
        action, revision: action === "inspect" ? null : review?.revision,
      });
      if (!sameView()) return;
      if (!valid(data, action) || (action !== "inspect" && data.shim !== review?.shim)) throw new Error();
      if (action === "fingerprint") {
        if (!release || !review || data.revision !== review.revision || data.path !== review.path
          || data.state !== review.state || artifactRelease(data.compatibility, data.path)?.line !== release.line) throw new Error();
        setComparison(!expected ? "measured" : data.artifact?.sha256 === expected ? "match" : "different");
      }
      setReview(data);
      if (action === "remove") setNote(t("orchestration.cliRemoved"));
    } catch {
      if (!sameView()) return;
      if (action !== "copy") setReview(undefined);
      setNote(t(action === "fingerprint" ? "orchestration.cliArtifactFailed"
        : action === "copy" ? "orchestration.cliCopyFailed" : "orchestration.cliFailed"));
    } finally {
      pending.current = false;
      if (live.current) setBusy(undefined);
    }
  }

  return <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3 break-all">
    <Button data-testid="fleet-cli-inspect" busy={busy === "inspect"} disabled={disabled || !!busy}
      onClick={() => void execute("inspect")}>{t("orchestration.cliInspect")}</Button>
    {review && <>
      {review.path && <div className="space-y-1">
        <p className="select-text" data-testid="fleet-cli-path">{review.path}</p>
        <Button data-testid="fleet-cli-copy" busy={busy === "copy"} disabled={disabled || !!busy}
          onClick={() => void execute("copy")}>{t("orchestration.cliCopy")}</Button>
      </div>}
      {review.path && review.compatibility !== undefined && !busy && !disabled && (
        <FleetCliCompatibility key={`release-${review.revision}`} expected={review.compatibility} />
      )}
      {release && (!busy || busy === "fingerprint") && !disabled && (
        <FleetCliArtifact platform={release.os} key={`artifact-${review.revision}`} pending={busy === "fingerprint"} disabled={disabled}
          measure={(expected) => void execute("fingerprint", expected)}
          artifact={review.artifact} comparison={comparison} />
      )}
      {review.executionIssue && <p role="alert" data-testid="fleet-cli-execution">
        {t(`orchestration.${issues[review.executionIssue]}`)}
      </p>}
      {(!review.executionIssue || review.state !== "missing") && (
        <p role="status" data-testid="fleet-cli-state">
          {t(review.state === "temporary" && release?.os === "macos"
            ? "orchestration.cliMacTemporary" : `orchestration.${labels[review.state]}`)}
        </p>
      )}
      {change && <>
        <p className="select-text" data-testid="fleet-cli-shim">{review.shim}</p>
        <label className="flex min-h-6 items-center gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid="fleet-cli-consent"
            disabled={disabled || !!busy || mismatch} checked={consent} onChange={(e) => setConsent(e.target.checked)} />
          {t(change === "install" ? "orchestration.cliCreateConsent" : "orchestration.cliRemoveConsent")}
        </label>
        <Button data-testid="fleet-cli-change" busy={busy === change} variant={change === "install" ? "primary" : "danger"}
          disabled={disabled || !!busy || !consent || mismatch} onClick={() => void execute(change)}>
          {t(change === "install" ? "orchestration.cliInstall" : "orchestration.cliRemove")}
        </Button>
      </>}
    </>}
    {note && <p role="status" data-testid="fleet-cli-note">{note}</p>}
    <FleetCliHistory generation={generation} disabled={disabled} />
  </section>;
}
