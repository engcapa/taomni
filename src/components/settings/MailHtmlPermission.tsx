import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { RefreshCw, ShieldCheck } from "lucide-react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { localHtmlMailIpc, type MailHtmlReview } from "../../lib/ipc/localHtmlMail";
import { isTauriRuntime } from "../../lib/runtime";
import { mailHtmlFailureLabel } from "../../lib/openFile/localHtmlMailError";
import { Button } from "../ui/Button";
import { CopyErrorDetails } from "../ui/Toast";

type Operation = "read" | "revoke";
type Failure = "html.mailReadFailed" | "html.mailRevokeFailed" | ReturnType<typeof mailHtmlFailureLabel>;

/** Short inspections should not flash a spinner. Once visible, keep it in
 * place until the user has had a chance to perceive the operation. */
async function withProgress<T>(run: () => Promise<T>, show: () => void): Promise<T> {
  let hideAfter = 0;
  const timer = window.setTimeout(() => {
    hideAfter = Date.now() + 300;
    show();
  }, 150);
  try {
    return await run();
  } finally {
    window.clearTimeout(timer);
    const remaining = hideAfter - Date.now();
    if (remaining > 0) await new Promise(resolve => window.setTimeout(resolve, remaining));
  }
}

/** Settings can inspect or withdraw a decision. Only a signed delivery and
 * the trusted native dialog can create one. */
export function MailHtmlPermission() {
  const t = useT();
  const title = useId();
  const status = useId();
  const native = isTauriRuntime();
  const [review, setReview] = useState<MailHtmlReview>();
  const [refreshed, setRefreshed] = useState(false);
  const [busy, setBusy] = useState<Operation | undefined>("read");
  const [spinner, setSpinner] = useState<Operation>();
  const [failure, setFailure] = useState<Failure>();
  const sequence = useRef(0);
  const deciding = useRef(false);
  const missed = useRef(false);
  const refreshButton = useRef<HTMLButtonElement>(null);
  const revokeButton = useRef<HTMLButtonElement>(null);
  const restore = useRef<Operation | undefined>(undefined);

  const read = useCallback(async (error?: Failure, manual = false) => {
    if (deciding.current) {
      missed.current = true;
      return;
    }
    const request = ++sequence.current;
    const current = () => request === sequence.current;
    setBusy("read");
    setRefreshed(false);
    setFailure(error);
    try {
      const next = await withProgress(localHtmlMailIpc.read, () => { if (current()) setSpinner("read"); });
      if (current()) {
        setReview(next);
        setRefreshed(manual);
      }
    } catch (cause) {
      if (current()) {
        setReview(undefined);
        setFailure(mailHtmlFailureLabel(cause) ?? "html.mailReadFailed");
      }
    } finally {
      if (current()) {
        setBusy(undefined);
        setSpinner(undefined);
      }
    }
  }, []);

  useEffect(() => {
    let disposed = false;
    const refresh = () => { if (!disposed) void read(); };
    refresh();
    let stop: (() => void) | undefined;
    if (native) {
      window.addEventListener("focus", refresh);
      void localHtmlMailIpc.listen(refresh).then(unlisten => {
        if (disposed) unlisten();
        else stop = unlisten;
      }).catch(() => undefined);
    }
    return () => {
      disposed = true;
      sequence.current++;
      stop?.();
      window.removeEventListener("focus", refresh);
    };
  }, [native, read]);

  useLayoutEffect(() => {
    if (busy || !restore.current) return;
    const previous = restore.current;
    restore.current = undefined;
    if (document.activeElement !== document.body &&
      !(document.activeElement === revokeButton.current && revokeButton.current?.disabled)) return;
    const target = previous === "revoke" && !revokeButton.current?.disabled
      ? revokeButton.current : refreshButton.current;
    target?.focus({ preventScroll: true });
  }, [busy]);

  const permission = review?.permission;
  const canRevoke = Boolean(permission?.scope || permission?.active || permission?.pending);
  const revoke = async () => {
    if (busy || deciding.current || !canRevoke || !review) return;
    const request = ++sequence.current;
    const current = () => request === sequence.current;
    deciding.current = true;
    missed.current = false;
    let refresh = false;
    let error: Failure | undefined;
    try {
      const approved = await confirmAppDialog({
        title: t("html.mailRevokeTitle"), message: t("html.mailRevokeBody"),
        confirmLabel: t("html.mailRevoke"), danger: true,
      });
      if (!approved || !current()) return;
      restore.current = "revoke";
      setBusy("revoke");
      setFailure(undefined);
      refresh = true;
      await withProgress(() => localHtmlMailIpc.revoke(review), () => { if (current()) setSpinner("revoke"); });
    } catch (cause) {
      error = mailHtmlFailureLabel(cause) ?? "html.mailRevokeFailed";
      refresh = true;
    } finally {
      deciding.current = false;
      if (current() && (refresh || missed.current)) {
        setSpinner(undefined);
        void read(error);
      }
    }
  };

  const state = permission?.scope ?? (permission?.pending ? "pending" : permission?.active ? "once" : "none");
  const labels = {
    none: "html.mailNone", pending: "html.mailPending", once: "html.mailOnce",
    session: "html.mailSession", persistent: "html.mailPersistent",
  } as const;

  return (
    <section aria-labelledby={title} aria-busy={Boolean(busy)} data-testid="mail-html-permission"
      className="mt-3 flex flex-wrap items-center gap-3 rounded border border-[var(--taomni-divider)] bg-[var(--taomni-bg)] p-3">
      <div className="min-w-0 flex-1 basis-64 space-y-1">
        <h4 id={title} className="flex items-center gap-2 text-ui-body font-semibold">
          <ShieldCheck aria-hidden="true" className="size-4 shrink-0" />{t("html.mailTitle")}
        </h4>
        <p className="text-ui-small text-[var(--taomni-text-muted)]">{t("html.mailDescription")}</p>
        {!native && <p data-testid="mail-html-native" className="text-ui-small">{t("html.mailNative")}</p>}
        <p id={status} role="status" data-testid="mail-html-state" data-state={permission ? state : undefined}
          className="text-ui-small">
          {spinner ? t(spinner === "revoke" ? "html.mailRevoking" : "html.mailReading")
            : permission && t(labels[state])}
          {refreshed && <span data-testid="mail-html-refreshed"> {t("html.mailRefreshed")}</span>}
        </p>
        {failure && <div role="alert" className="flex flex-wrap items-center gap-2 text-ui-small text-ui-danger">
          {t(failure)}<CopyErrorDetails message={t(failure)} />
        </div>}
      </div>
      <div className="flex flex-wrap gap-2">
        <Button ref={refreshButton} data-testid="mail-html-refresh" busy={spinner === "read"} disabled={Boolean(busy)}
          onClick={() => { restore.current = "read"; void read(undefined, true); }}>
          <RefreshCw className="size-3.5" aria-hidden="true" />{t("html.mailRefresh")}
        </Button>
        <Button ref={revokeButton} data-testid="mail-html-revoke" variant="danger" aria-describedby={status}
          busy={spinner === "revoke"} disabled={Boolean(busy) || !canRevoke} onClick={() => void revoke()}>
          {t("html.mailRevoke")}
        </Button>
      </div>
    </section>
  );
}
