import { useId, useState } from "react";
import { useT } from "../../lib/i18n";
import { Button } from "../ui/Button";

export type CliArtifact = { sha256: string; bytes: number };
export type CliComparison = "measured" | "match" | "different";

export function validCliArtifact(value: unknown): value is CliArtifact {
  if (!value || typeof value !== "object" || Object.keys(value).sort().join(" ") !== "bytes sha256") return false;
  const { sha256, bytes } = value as Record<string, unknown>;
  return typeof sha256 === "string" && /^[0-9a-f]{64}$/.test(sha256) && typeof bytes === "number"
    && Number.isSafeInteger(bytes) && bytes > 0 && bytes <= 256 * 1024 * 1024;
}

export function FleetCliArtifact({
  disabled, pending, measure, artifact, comparison, platform,
}: {
  platform: string;
  disabled: boolean;
  pending: boolean;
  measure: (expected: string) => void;
  artifact?: CliArtifact;
  comparison?: CliComparison;
}) {
  const t = useT();
  const help = useId();
  const [value, setValue] = useState("");
  const [oversize, setOversize] = useState(false);
  const invalid = oversize || (!!value && !/^[0-9a-fA-F]{64}$/.test(value));
  function edit(text: string) {
    setOversize(text.length > 64);
    setValue(text.length > 64 ? "" : text);
  }
  function read() {
    if (invalid || disabled || pending) return;
    measure(value.toLowerCase());
    edit("");
  }
  return <div className="space-y-2">
    <label className="block space-y-1">
      <span>{t("orchestration.cliArtifactLabel")}</span>
      <input type="text" className="taomni-input w-full font-mono" readOnly={pending}
        data-testid="fleet-cli-artifact-input" value={value} disabled={disabled}
        aria-invalid={invalid} aria-describedby={help} autoComplete="off" spellCheck={false}
        onChange={(e) => edit(e.target.value)}
        onPaste={(e) => {
          // Single-line inputs silently strip embedded newlines.
          if (pending) return;
          const raw = e.clipboardData.getData("text/plain");
          if (/[\r\n]/.test(raw)) {
            e.preventDefault();
            setOversize(true);
            setValue("");
          }
        }}
        onKeyDown={(e) => {
          if (e.key !== "Enter" && e.key !== "Escape") return;
          if (e.nativeEvent.isComposing || e.keyCode === 229) {
            e.stopPropagation();
            return;
          }
          if (e.key === "Escape" && !value && !oversize) return;
          e.stopPropagation();
          e.preventDefault();
          if (e.repeat || pending) return;
          if (e.key === "Escape") edit("");
          else read();
        }} />
    </label>
    <p id={help} role={invalid ? "alert" : "status"} data-testid="fleet-cli-artifact-help">
      {t(invalid ? "orchestration.cliArtifactInvalid" : platform === "windows"
        ? "orchestration.cliArtifactWindows" : platform === "macos"
          ? "orchestration.cliArtifactMacos" : "orchestration.cliArtifactHint")}
    </p>
    <Button data-testid="fleet-cli-artifact-check" busy={pending} disabled={disabled || pending || invalid}
      onClick={read}>{t(value ? "orchestration.cliArtifactCompare" : "orchestration.cliArtifactRead")}</Button>
    {pending && <p role="status">{t("orchestration.cliArtifactReading")}</p>}
    {artifact && comparison && !pending && !disabled && !value && !oversize && <>
      <p className="select-text" data-testid="fleet-cli-artifact-digest">
        {t("orchestration.cliArtifactSize")} {artifact.bytes} · SHA-256 <code>{artifact.sha256}</code>
      </p>
      <p role={comparison === "different" ? "alert" : "status"} data-testid="fleet-cli-artifact-status">
        {t(comparison === "different" ? "orchestration.cliArtifactDifferent" : comparison === "match"
          ? "orchestration.cliArtifactMatch" : "orchestration.cliArtifactMeasured")}
      </p>
    </>}
  </div>;
}
