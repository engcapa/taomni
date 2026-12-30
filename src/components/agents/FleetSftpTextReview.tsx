import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useLocale, useT } from "../../lib/i18n";
import type { DatabaseBinding, DatabaseRecord } from "../../lib/orchestration/databaseSession";
import { authorizeText, readText, type TextReview } from "../../lib/orchestration/sftpPublicText";
import { Button } from "../ui/Button";

interface Props {
  binding: DatabaseBinding;
  record: DatabaseRecord;
  agent: string;
  current: () => boolean;
  refresh: (lost: boolean) => void;
  withdraw: () => void;
}

// Network reads are managed by the existing operation. This component
// displays a single volatile preview. It never keeps text in the store.
export function FleetSftpTextReview({ binding, record, agent, current, refresh, withdraw }: Props) {
  const t = useT();
  const { locale } = useLocale();
  const [page, setPage] = useState<TextReview>();
  const [consent, setConsent] = useState<string>();
  const [stage, setStage] = useState<"opening" | "reviewing" | "submitting">();
  const [notice, setNotice] = useState<"invalid" | "expired" | "hidden">();
  const open = useRef<HTMLButtonElement>(null);
  const check = useRef<HTMLInputElement>(null);
  const mounted = useRef(false);
  const operation = useRef(0);
  const pending = useRef(false);
  const dialog = useRef<AbortController | undefined>(undefined);
  const deadline = record.expiresAtMs;

  function forget(reason?: typeof notice) {
    operation.current++;
    dialog.current?.abort();
    if (!mounted.current) return;
    setConsent(undefined);
    setPage(undefined);
    setNotice(reason);
    if (!pending.current) setStage(undefined);
  }

  useLayoutEffect(() => {
    mounted.current = true;
    const hide = () => {
      if (document.visibilityState !== "visible") forget("hidden");
    };
    const expire = setTimeout(() => forget("expired"), Math.max(0, deadline - Date.now()));
    document.addEventListener("visibilitychange", hide);
    return () => {
      mounted.current = false;
      operation.current++;
      dialog.current?.abort();
      clearTimeout(expire);
      document.removeEventListener("visibilitychange", hide);
    };
  }, [deadline]);

  useEffect(() => {
    if (stage || !current() || document.visibilityState === "hidden") return;
    if (page) check.current?.focus();
    else if (notice === "invalid" || notice === "hidden") open.current?.focus();
  }, [stage, page, notice]);

  function live(id: number) {
    return mounted.current && current() && id === operation.current
      && deadline > Date.now() && document.visibilityState !== "hidden";
  }

  async function show() {
    if (pending.current || page || !live(operation.current)) return;
    pending.current = true;
    const ticket = ++operation.current;
    setStage("opening");
    setNotice(undefined);
    try {
      const value = await readText(binding, record, agent);
      if (live(ticket)) setPage(value);
    } catch {
      if (live(ticket)) forget("invalid");
    } finally {
      pending.current = false;
      if (mounted.current) setStage(undefined);
    }
  }

  async function approve() {
    if (pending.current || !page || consent !== page.view || !live(operation.current)) return;
    pending.current = true;
    const ticket = ++operation.current;
    const controller = new AbortController();
    dialog.current = controller;
    let sent = false;
    setConsent(undefined);
    setStage("reviewing");
    try {
      const remote = page.target;
      const host = remote.host.includes(":") ? "[" + remote.host + "]" : remote.host;
      const via = page.route.mode === "custom" ? page.route.url
        : t(page.route.mode === "settings" ? "orchestration.usageProxySettings" : "orchestration.usageProxyDirect");
      const ok = await confirmAppDialog({
        title: t("orchestration.sftpTextConfirmTitle"), danger: true, signal: controller.signal,
        message: t("orchestration.sftpTextSendConsent", {
          agent, task: binding.taskId, dispatch: record.dispatchId, operation: record.operationId,
          route: via, server: remote.principal + "@" + host + ":" + remote.port, fingerprint: remote.ssh.hostKeySha256,
          bytes: page.bytes, digest: page.sha256, expires: new Date(deadline).toLocaleString(locale),
        }),
        confirmLabel: t("orchestration.sftpTextSendConfirm"),
      });
      if (!live(ticket) || controller.signal.aborted) return;
      if (!ok) {
        forget();
        withdraw();
        return;
      }
      sent = true;
      setPage(undefined);
      setStage("submitting");
      await authorizeText(binding, page);
      if (mounted.current && current()) refresh(false);
    } catch {
      if (sent && mounted.current && current()) refresh(true);
      else if (live(ticket)) forget("invalid");
    } finally {
      dialog.current = undefined;
      pending.current = false;
      if (mounted.current) setStage(undefined);
    }
  }

  const pin = page?.target.ssh;
  return <section className="min-w-0 space-y-2" data-testid="fleet-sftp-text-review">
    <p>{t("orchestration.sftpTextLimit", { expires: new Date(deadline).toLocaleString(locale) })}</p>
    {notice && <p data-testid="fleet-sftp-text-notice" role="alert">
      {t(notice === "expired" ? "orchestration.sftpTextExpired"
        : notice === "hidden" ? "orchestration.sftpTextHidden" : "orchestration.sftpTextInvalid")}
    </p>}
    {!page && <Button ref={open} data-testid="fleet-sftp-text-open" busy={!!stage}
      disabled={!!stage || notice === "expired"} onClick={() => void show()}>
      {t("orchestration.sftpTextOpen")}
    </Button>}
    {page && pin && <>
      <div className="break-all" data-testid="fleet-sftp-text-identity">
        <p>{t("orchestration.sftpTextOwner", {
          task: binding.taskId, agent, dispatch: record.dispatchId, operation: record.operationId,
        })}</p>
        <p className="font-mono">
          {page.target.principal}@{page.target.host.includes(":") ? "[" + page.target.host + "]" : page.target.host}:{page.target.port}
          {" · /"}{pin.fileName}{" · "}{t(page.target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")}
        </p>
        <p className="font-mono">{pin.hostKeySha256}</p>
        <p>{page.route.mode === "custom" ? page.route.url
          : t(page.route.mode === "settings" ? "orchestration.usageProxySettings" : "orchestration.usageProxyDirect")}</p>
        <p>{t("orchestration.sftpReleaseTimes", {
          root: new Date(pin.publicText.rootModifiedSeconds * 1000).toISOString(),
          file: new Date(pin.publicText.fileModifiedSeconds * 1000).toISOString(),
        })}</p>
        <p>{t("orchestration.remoteFilePin", { bytes: page.bytes, digest: page.sha256 })}</p>
      </div>
      <p>{t("orchestration.sftpTextWarning")}</p>
      <pre dir="ltr" data-testid="fleet-sftp-text-body"
        className="break-all whitespace-pre-wrap rounded border border-[var(--taomni-card-border)] p-2 font-mono">{page.text}</pre>
      <label className="flex min-h-6 items-start gap-2">
        <input ref={check} type="checkbox" className="taomni-checkbox" data-testid="fleet-sftp-text-share"
          checked={consent === page.view} disabled={!!stage} onChange={(e) => setConsent(e.target.checked ? page.view : undefined)} />
        {t("orchestration.sftpTextShare", { agent, task: binding.taskId })}
      </label>
      <div className="flex flex-wrap items-center gap-2">
        <Button data-testid="fleet-sftp-text-hide" disabled={!!stage}
          onClick={() => forget("hidden")}>{t("orchestration.sftpTextHide")}</Button>
        <Button data-testid="fleet-sftp-text-send" variant="primary" busy={!!stage}
          disabled={!!stage || consent !== page.view} onClick={() => void approve()}>
          {t("orchestration.sftpTextSend")}
        </Button>
      </div>
    </>}
  </section>;
}
