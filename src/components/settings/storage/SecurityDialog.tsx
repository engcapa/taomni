import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { useT } from "../../../lib/i18n";
import { Button } from "../../ui/Button";
import { Modal } from "../../ui/Modal";

export interface Credentials { password: string; name: string; code: string; passphrase: string }
export interface SecurityDialogProps {
  title: string;
  submitLabel: string;
  error?: string;
  busy: boolean;
  onCancel: () => void;
  onSubmit: (values: Credentials) => void;
  children?: ReactNode;
  returnFocus?: HTMLElement | null;
  name?: boolean;
  code?: boolean;
  backup?: "export" | "open";
  danger?: boolean;
  prefix?: string;
}

function clearFields(form: HTMLFormElement | null) {
  // Assign through the input setter to reset React's value tracker too.
  form?.querySelectorAll("input").forEach((input) => { input.value = ""; });
}

export function SecurityDialog({
  title, submitLabel, error, busy, onCancel, onSubmit, children, returnFocus,
  name, code, backup, danger, prefix = "storage-security",
}: SecurityDialogProps) {
  const t = useT();
  const id = useId();
  const form = useRef<HTMLFormElement>(null);
  const [valid, setValid] = useState(false);
  const [invalid, setInvalid] = useState("");
  const message = invalid ? t("centralStorage." + invalid) : error;
  const exporting = backup === "export";
  const errorField = invalid === "badDeviceName" ? "name" : invalid ? "passphrase" : "password";

  useEffect(() => {
    const clear = () => {
      clearFields(form.current);
      setValid(false);
      if (!busy) onCancel();
    };
    const hidden = () => { if (document.hidden) clear(); };
    window.addEventListener("blur", clear);
    document.addEventListener("visibilitychange", hidden);
    return () => {
      window.removeEventListener("blur", clear);
      document.removeEventListener("visibilitychange", hidden);
    };
  }, [busy, onCancel]);

  useEffect(() => {
    if (busy || !message) return;
    form.current?.querySelector<HTMLInputElement>('[name="' + errorField + '"]')?.focus();
  }, [message, busy, errorField]);

  function field(key: keyof Credentials | "repeat", label: string) {
    const failed = !!message && key === errorField;
    return <label className="block">{t("centralStorage." + label)} *
      <input className="taomni-input mt-1 w-full" data-testid={prefix + "-" + key}
        name={key} type={key === "name" ? "text" : "password"} disabled={busy}
        autoComplete="off" required aria-required="true" spellCheck={false} autoCapitalize="none"
        aria-invalid={failed || undefined} aria-describedby={failed ? id + "-error" : undefined} />
    </label>;
  }

  function complete(element: HTMLFormElement) {
    return Array.from(element.querySelectorAll("input")).every((input) => input.value.trim().length > 0);
  }

  return <Modal title={title} testId={prefix + "-dialog"} initialFocus="input" returnFocus={returnFocus}
    onCancel={() => { if (!busy) onCancel(); }} footer={<>
      <Button data-testid={prefix + "-cancel"} disabled={busy} onClick={onCancel}>{t("centralStorage.cancel")}</Button>
      <Button type="submit" form={id} variant={danger ? "danger" : "primary"}
        data-testid={prefix + "-submit"} busy={busy} disabled={!valid}>{submitLabel}</Button>
    </>}>
    <div className="space-y-3 text-ui-body">
      {children}
      {message && <p role="alert" className="text-ui-danger" id={id + "-error"}>{message}</p>}
      <form autoComplete="off" ref={form} id={id} className="space-y-2"
        onChange={(e) => { setInvalid(""); setValid(complete(e.currentTarget)); }}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.nativeEvent.isComposing || e.keyCode === 229 || danger)) e.preventDefault();
        }}
        onSubmit={(e) => {
          e.preventDefault();
          if (busy || !complete(e.currentTarget)) return;
          const data = new FormData(e.currentTarget);
          const value = (field: string) => String(data.get(field) ?? "");
          const password = value("password");
          const passphrase = value("passphrase");
          const device = value("name").trim();
          if (name && (new TextEncoder().encode(device).length > 96 || /[\p{Cc}\u202a-\u202e\u2066-\u2069]/u.test(device))) {
            setInvalid("badDeviceName");
            return;
          }
          if (exporting && [...passphrase.trim()].length < 12) {
            setInvalid("shortPassphrase");
            return;
          }
          if (exporting && (password === passphrase || passphrase !== value("repeat"))) {
            setInvalid(password === passphrase ? "independentPassword" : "differentPasswords");
            return;
          }
          clearFields(e.currentTarget);
          setValid(false);
          setInvalid("");
          onSubmit({ password, passphrase, name: device, code: value("code").trim() });
        }}>
        {name && field("name", "localDevice")}
        {code && field("code", "unifiedCode")}
        {backup && <>
          <p className="text-[var(--taomni-text-muted)]">{t("centralStorage.backupHint")}</p>
          {field("passphrase", "backupPassphrase")}
          {exporting && field("repeat", "repeatPassphrase")}
        </>}
        {field("password", "master")}
        <p role="status" className="text-ui-small text-[var(--taomni-text-muted)]">
          {t(busy ? "centralStorage.securityBusy" : "centralStorage.reverify")}
        </p>
      </form>
    </div>
  </Modal>;
}

export type Challenge = Pick<SecurityDialogProps, "title" | "name" | "code" | "backup" | "danger" | "children"> & {
  target: HTMLElement | null;
  submitLabel?: string;
  secretResult?: boolean;
  action: (values: Credentials, current: () => boolean) => Promise<void>;
};
export type Ask = (challenge: Challenge) => void;
