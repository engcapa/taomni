import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { AlertTriangle, Check, Copy, RotateCw } from "lucide-react";
import { useWindowAppearance } from "../../hooks/useWindowAppearance";
import { useT } from "../../lib/i18n";
import { isTauriRuntime } from "../../lib/runtime";
import { Button } from "../ui/Button";

export const APP_CRASH_RELOAD_STORAGE_KEY = "taomni.appCrash.lastReloadAt.v1";
export const APP_CRASH_RELOAD_COOLDOWN_MS = 60_000;
const COPY_FEEDBACK_MS = 1_500;

function readCooldownRemainingSeconds(now = Date.now()): number {
  try {
    const raw = window.sessionStorage.getItem(APP_CRASH_RELOAD_STORAGE_KEY);
    if (!raw) return 0;
    const last = Number(raw);
    if (!Number.isFinite(last) || last <= 0 || last > now + APP_CRASH_RELOAD_COOLDOWN_MS) return 0;
    const remainingMs = last + APP_CRASH_RELOAD_COOLDOWN_MS - now;
    return remainingMs > 0 ? Math.ceil(remainingMs / 1000) : 0;
  } catch {
    return 0;
  }
}

function recordReloadAttempt(now = Date.now()): void {
  try {
    window.sessionStorage.setItem(APP_CRASH_RELOAD_STORAGE_KEY, String(now));
  } catch {
    // sessionStorage may be blocked in restricted contexts; proceed with reload.
  }
}

async function defaultCopyText(text: string): Promise<void> {
  if (typeof navigator !== "undefined" && navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return;
    } catch {
      if (!isTauriRuntime()) throw new Error("Clipboard write failed");
    }
  }
  if (isTauriRuntime()) {
    await invoke("clipboard_write_text", { text });
    return;
  }
  throw new Error("Clipboard API unavailable");
}

export interface AppCrashProps {
  error: unknown;
  componentStack?: string;
  phase: "startup" | "ui";
  onReload?: () => void;
  copyText?: (text: string) => Promise<void>;
}

export function AppCrash({
  error,
  componentStack = "",
  phase,
  onReload,
  copyText = defaultCopyText,
}: AppCrashProps) {
  useWindowAppearance();
  const t = useT();
  const [cooldownSeconds, setCooldownSeconds] = useState<number>(() => readCooldownRemainingSeconds());
  const [copyState, setCopyState] = useState<"idle" | "copied" | "failed">("idle");
  const copyTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const report = useMemo(() => {
    const message = error instanceof Error ? error.message : String(error);
    return componentStack ? `${message}\n\n--- React component stack ---\n${componentStack}` : message;
  }, [error, componentStack]);

  useEffect(() => {
    if (cooldownSeconds <= 0) return;
    const handle = window.setInterval(() => {
      const remaining = readCooldownRemainingSeconds();
      setCooldownSeconds(remaining);
    }, 1_000);
    return () => window.clearInterval(handle);
  }, [cooldownSeconds > 0]);

  useEffect(() => () => {
    if (copyTimer.current) clearTimeout(copyTimer.current);
  }, []);

  const startup = phase === "startup";
  const reloadDisabled = cooldownSeconds > 0;

  const handleReload = () => {
    const remaining = readCooldownRemainingSeconds();
    if (remaining > 0) {
      setCooldownSeconds(remaining);
      return;
    }
    recordReloadAttempt();
    setCooldownSeconds(Math.ceil(APP_CRASH_RELOAD_COOLDOWN_MS / 1000));
    if (onReload) {
      onReload();
    } else {
      window.location.reload();
    }
  };

  const handleCopy = () => {
    if (copyTimer.current) {
      clearTimeout(copyTimer.current);
      copyTimer.current = null;
    }
    void copyText(report).then(
      () => {
        setCopyState("copied");
        copyTimer.current = setTimeout(() => {
          copyTimer.current = null;
          setCopyState("idle");
        }, COPY_FEEDBACK_MS);
      },
      () => {
        setCopyState("failed");
      },
    );
  };

  return (
    <main
      data-testid="app-crash"
      className="min-h-screen overflow-auto bg-[var(--taomni-bg)] p-6 text-[var(--taomni-text)]"
    >
      <div className="mx-auto flex max-w-3xl flex-col gap-4">
        <header className="flex items-start gap-3">
          <AlertTriangle
            aria-hidden="true"
            className="mt-0.5 size-5 shrink-0 text-ui-danger"
          />
          <div className="flex min-w-0 flex-col gap-1">
            <h1 data-testid="app-crash-title" className="text-ui-heading font-semibold text-[var(--taomni-text)]">
              {startup ? t("recovery.appCrash.startupTitle") : t("recovery.appCrash.uiTitle")}
            </h1>
            <p data-testid="app-crash-description" className="text-ui-body text-[var(--taomni-text)]">
              {startup ? t("recovery.appCrash.startupDescription") : t("recovery.appCrash.uiDescription")}
            </p>
            <p data-testid="app-crash-next-step" className="text-ui-small text-[var(--taomni-text-muted)]">
              {t("recovery.appCrash.nextStep")}
            </p>
          </div>
        </header>

        <div className="flex flex-wrap items-center gap-2">
          <Button
            variant="default"
            data-testid="app-crash-copy"
            onClick={handleCopy}
          >
            {copyState === "copied" ? (
              <Check aria-hidden="true" className="size-3.5 shrink-0" />
            ) : (
              <Copy aria-hidden="true" className="size-3.5 shrink-0" />
            )}
            {copyState === "copied" ? t("recovery.appCrash.copied") : t("recovery.appCrash.copyDetails")}
          </Button>
          <Button
            variant="primary"
            data-testid="app-crash-reload"
            disabled={reloadDisabled}
            aria-describedby={reloadDisabled ? "app-crash-reload-cooldown" : undefined}
            onClick={handleReload}
          >
            <RotateCw aria-hidden="true" className="size-3.5 shrink-0" />
            {t("recovery.appCrash.reload")}
          </Button>
        </div>

        {reloadDisabled && (
          <p
            id="app-crash-reload-cooldown"
            data-testid="app-crash-reload-cooldown"
            role="status"
            aria-live="polite"
            className="text-ui-small text-[var(--taomni-text)]"
          >
            {t("recovery.appCrash.reloadCooldown", { seconds: cooldownSeconds })}
          </p>
        )}

        <p
          data-testid="app-crash-copy-status"
          role="status"
          aria-live="polite"
          className={
            copyState === "failed"
              ? "text-ui-small text-ui-danger"
              : copyState === "copied"
                ? "text-ui-small text-[var(--taomni-text)]"
                : "sr-only"
          }
        >
          {copyState === "copied"
            ? t("recovery.appCrash.copiedStatus")
            : copyState === "failed"
              ? t("recovery.appCrash.copyFailed")
              : ""}
        </p>

        <section aria-label={t("recovery.appCrash.detailsLabel")} className="flex flex-col gap-1.5">
          <h2 className="text-ui-small font-medium text-[var(--taomni-text-muted)]">
            {t("recovery.appCrash.detailsLabel")}
          </h2>
          <pre
            data-testid="app-crash-detail"
            className="m-0 max-h-96 overflow-auto whitespace-pre-wrap break-words select-text rounded border border-[var(--taomni-divider)] bg-[var(--taomni-panel-bg)] p-3 taomni-mono text-ui-small text-[var(--taomni-text)]"
          >
            {report}
          </pre>
        </section>
      </div>
    </main>
  );
}
