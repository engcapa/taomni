import { useId, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { Button } from "../ui/Button";

type Result = "match" | "different" | "invalid";

// Match the compact line printed by the companion itself. Reformatting
// arbitrary JSON would silently drop duplicate fields and hide extra output.
const fields = "agentLlm architecture cliPairing ok os protocol";
const protocolName = "taomni.orchestration.contract.v1";
const pairing = /^pair:([0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?):[a-f0-9]{64}$/;

function release(value: unknown, expected = true) {
  if (!value || typeof value !== "object" || Object.keys(value).sort().join(" ") !== fields) return;
  const { ok, protocol, cliPairing, os, architecture, agentLlm } = value as Record<string, unknown>;
  if (ok !== true || protocol !== protocolName || typeof cliPairing !== "string" || cliPairing.length > 160
    || (os !== "linux" && os !== "macos" && os !== "windows")
    || (architecture !== "x86_64" && architecture !== "aarch64")
    || typeof agentLlm !== "boolean" || (expected && agentLlm !== (os === "linux"))) return;
  const version = pairing.exec(cliPairing)?.[1];
  if (!version) return;
  return {
    os, architecture,
    target: `${version} · ${os} · ${architecture}`,
    line: JSON.stringify({ ok, protocol, cliPairing, os, architecture, agentLlm }),
  };
}

export function artifactRelease(value: unknown, path: string | null) {
  const expected = release(value);
  if (!expected || !path) return;
  if (expected.os === "linux" && path.startsWith("/") && path.endsWith("/taomni-cli")) return expected;
  if (expected.os === "macos" && path.startsWith("/") && path.endsWith(".app/Contents/MacOS/taomni-cli")) {
    const parts = path.slice(1).split("/");
    if (parts.at(-4) !== ".app" && parts.every((name) => name && name !== "." && name !== "..")
      && !/[\r\n\0]/.test(path)) return expected;
  }
  if (expected.os === "windows" && expected.architecture === "x86_64"
    && /^(?:\\\\\?\\)?[A-Za-z]:\\/.test(path) && path.endsWith("\\taomni-cli.exe")) return expected;
}

function compare(raw: string, expected: string): Result {
  const line = raw.replace(/\r?\n$/, "");
  if (line === expected) return "match";
  if (line.length <= 512 && line.startsWith("{") && line.endsWith("}")) {
    try {
      const parsed: unknown = JSON.parse(line);
      if (release(parsed, false)?.line === line) return "different";
    } catch {
      // Do not echo, persist or forward untrusted text.
    }
  }
  return "invalid";
}

export function FleetCliCompatibility({ expected }: { expected: unknown }) {
  const t = useT();
  const description = useId();
  const field = useRef<HTMLTextAreaElement>(null);
  const [text, setText] = useState("");
  const [result, setResult] = useState<Result>();
  const target = release(expected);
  if (!target) return <p role="alert" data-testid="fleet-cli-pair-error">{t("orchestration.cliPairUnavailable")}</p>;

  function update(value: string) {
    if (value.length > 512) {
      setText("");
      setResult("invalid");
      return;
    }
    setText(value);
    setResult(undefined);
  }

  function check() {
    if (!target || !text) return;
    setResult(compare(text, target.line));
    setText("");
    field.current?.focus();
  }

  return <div className="space-y-2">
    <p className="select-text" data-testid="fleet-cli-pair-target">
      {t("orchestration.cliPairTarget")} {target.target}
    </p>
    <p className="select-text" data-testid="fleet-cli-pair-command">
      {t("orchestration.cliPairCommand")} <code>orchestration compatibility --json</code>
    </p>
    <label className="block space-y-1">
      <span>{t("orchestration.cliPairLabel")}</span>
      <textarea className="taomni-input w-full font-mono" value={text} ref={field}
        rows={2} data-testid="fleet-cli-pair-input" aria-describedby={description}
        autoComplete="off" spellCheck={false} aria-invalid={result === "invalid"}
        onChange={(e) => update(e.target.value)}
        onKeyDown={(e) => {
          if (e.key !== "Enter" && e.key !== "Escape") return;
          if (e.nativeEvent.isComposing || e.keyCode === 229) {
            e.stopPropagation();
            return;
          }
          if (e.key === "Escape" && (text || result)) {
            e.stopPropagation();
            e.preventDefault();
            if (!e.repeat) update("");
          } else if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
            e.stopPropagation();
            e.preventDefault();
            if (!e.repeat) check();
          }
        }} />
    </label>
    <Button data-testid="fleet-cli-pair-check" disabled={!text} onClick={check}>
      {t("orchestration.cliPairCheck")}
    </Button>
    <p id={description} data-testid="fleet-cli-pair-status"
      role={result === "invalid" || result === "different" ? "alert" : "status"}>
      {t(result === "invalid" ? "orchestration.cliPairInvalid" : result === "different"
        ? "orchestration.cliPairDifferent" : result === "match"
          ? "orchestration.cliPairMatch" : "orchestration.cliPairHint")}
    </p>
  </div>;
}
