import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { notifyClipboardWritten, subscribeClipboardWrites } from "../../../lib/clipboardOwnership";
import { useT } from "../../../lib/i18n";
import { isTauriRuntime } from "../../../lib/runtime";
import { useVaultStore } from "../../../stores/vaultStore";
import type { Recovery } from "../../../lib/storageSecurity";
import { Button } from "../../ui/Button";
import { Modal } from "../../ui/Modal";

async function digest(value: string) {
  const data = new TextEncoder().encode(value);
  try {
    return new Uint8Array(await crypto.subtle.digest("SHA-256", data));
  } finally { data.fill(0); }
}

async function write(text: string) {
  if (isTauriRuntime()) await invoke("clipboard_write_text", { text });
  else await navigator.clipboard.writeText(text);
  notifyClipboardWritten();
}

// Never keep the recovery code alive in the timer. Other clipboard owners,
// including a subsequent explicit copy inside this window, must win.
function scheduleClear(expected: Uint8Array, expires: number) {
  let changed = false;
  const stop = subscribeClipboardWrites(() => { changed = true; });
  async function clear() {
    try {
      if (changed) return;
      const read = () => isTauriRuntime() ? invoke<string>("clipboard_read_text") : navigator.clipboard.readText();
      const current = await read();
      const observed = await digest(current);
      if (changed || !observed.every((byte, i) => expected[i] === byte)) return;
      if ((await read()) === current && !changed) await write("");
    } finally { stop(); }
  }
  window.setTimeout(() => { void clear().catch(() => undefined); }, Math.max(0, expires - Date.now()));
}

export interface DisplayedRecovery extends Recovery {
  expires: number;
  target: HTMLElement | null;
  label: string;
  creating: boolean;
}

export function RecoveryDialog({ recovery, close, create }: {
  recovery: DisplayedRecovery;
  close: () => void;
  create: () => void;
}) {
  const t = useT();
  const [visible, setVisible] = useState(false);
  const [saved, setSaved] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const active = useRef(false);
  const expires = recovery.expires;

  useEffect(() => {
    active.current = true;
    const timer = window.setTimeout(close, Math.max(0, expires - Date.now()));
    return () => { active.current = false; window.clearTimeout(timer); };
  }, [expires, close]);

  async function copy() {
    setBusy(true);
    try {
      const fingerprint = await digest(recovery.code);
      if (!active.current || Date.now() >= expires) return;
      await write(recovery.code);
      scheduleClear(fingerprint, expires);
      setMessage("recoveryCopied");
    } catch { setMessage("recoveryCopyFailed"); }
    finally { setBusy(false); }
  }

  return <Modal testId="storage-recovery-dialog" title={t("centralStorage.code")} onCancel={close}
    returnFocus={recovery.target} initialFocus='[data-testid="storage-recovery-show"]'
    footer={<>
      <Button data-testid="storage-recovery-close" onClick={close}>{t("centralStorage.close")}</Button>
      {recovery.creating && <Button variant="primary" data-testid="storage-security-create"
        disabled={!saved || busy} onClick={() => Date.now() < expires ? create() : close()}>
        {t("centralStorage.createStore")}
      </Button>}
    </>}>
    <div className="space-y-3 text-ui-body">
      <p className="break-all">{recovery.label}</p>
      <p>{t("centralStorage.keepRecovery")}</p>
      <label className="block">{t("centralStorage.code")}
        <input className="taomni-input mt-1 w-full font-mono" data-testid="storage-recovery-code"
          type={visible ? "text" : "password"} value={visible ? recovery.code : "••••••••"}
          readOnly autoComplete="off" spellCheck={false} onCopy={(event) => event.preventDefault()} />
      </label>
      <div className="flex flex-wrap gap-2">
        <Button data-testid="storage-recovery-show" onClick={() => setVisible(!visible)}>
          {t(visible ? "centralStorage.hideCode" : "centralStorage.showCode")}
        </Button>
        <Button data-testid="storage-recovery-copy" busy={busy} onClick={() => void copy()}>
          {t("centralStorage.copyRecovery")}
        </Button>
      </div>
      <p className="text-ui-small text-[var(--taomni-text-muted)]">{t("centralStorage.recoveryPrivacy")}</p>
      {message && <p role="status">{t("centralStorage." + message)}</p>}
      {recovery.creating && <label className="flex min-h-6 items-center gap-2">
        <input className="taomni-checkbox" data-testid="storage-recovery-saved" type="checkbox" checked={saved}
          onChange={(e) => setSaved(e.target.checked)} />{t("centralStorage.saved")}
      </label>}
    </div>
  </Modal>;
}

// The legacy create wizard owns an uncommitted code. Hide it on blur while
// preserving the original code and the user's place in that wizard.
export function LegacyRecoveryField({ code, testId }: { code: string; testId: string }) {
  const t = useT();
  const [visible, setVisible] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const stamp = useRef(0);

  useEffect(() => {
    const hide = () => { stamp.current++; setVisible(false); };
    const hidden = () => { if (document.hidden) hide(); };
    window.addEventListener("blur", hide);
    document.addEventListener("visibilitychange", hidden);
    const stop = useVaultStore.subscribe((state, previous) => {
      if (state.securityEpoch !== previous.securityEpoch) hide();
    });
    const timer = visible ? window.setTimeout(hide, 30_000) : undefined;
    return () => {
      stamp.current++;
      stop();
      window.removeEventListener("blur", hide);
      document.removeEventListener("visibilitychange", hidden);
      window.clearTimeout(timer);
    };
  }, [visible]);

  async function copy() {
    const attempt = stamp.current;
    setBusy(true);
    try {
      const fingerprint = await digest(code);
      if (attempt !== stamp.current) return;
      await write(code);
      scheduleClear(fingerprint, Date.now() + 30_000);
      setMessage("recoveryCopied");
    } catch { setMessage("recoveryCopyFailed"); }
    finally { setBusy(false); }
  }

  return <div className="space-y-2">
    <label className="block">{t("centralStorage.code")} *
      <input className="taomni-input mt-1 w-full font-mono" data-testid={testId} value={code}
        type={visible ? "text" : "password"} required aria-required="true" readOnly
        autoComplete="off" spellCheck={false} onCopy={(event) => event.preventDefault()} />
    </label>
    <div className="flex flex-wrap gap-2">
      <Button data-testid="storage-legacy-show" onClick={() => setVisible(!visible)}>
        {t(visible ? "centralStorage.hideCode" : "centralStorage.showCode")}
      </Button>
      <Button data-testid="storage-legacy-copy" busy={busy} onClick={() => void copy()}>
        {t("centralStorage.copyRecovery")}
      </Button>
    </div>
    <p className="text-ui-small text-[var(--taomni-text-muted)]">{t("centralStorage.legacyPrivacy")}</p>
    {message && <p role="status">{t("centralStorage." + message)}</p>}
  </div>;
}
