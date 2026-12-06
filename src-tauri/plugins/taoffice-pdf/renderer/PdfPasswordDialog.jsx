import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";

const { React } = globalThis.__taomniHost;

export function PdfPasswordDialog({ name, rejected, returnFocus, label, unlock, onCancel }) {
  const input = React.useRef(null);
  const request = React.useRef(false);
  const composing = React.useRef(false);
  const form = React.useId();
  const [busy, setBusy] = React.useState(false);

  async function submit(event) {
    event.preventDefault();
    if (request.current || composing.current || !input.current?.value) return;
    const field = input.current;
    const password = field.value;
    field.value = "";
    request.current = true;
    setBusy(true);
    try {
      await unlock(password);
    } finally {
      request.current = false;
      setBusy(false);
    }
  }

  return <Modal title={label("打开加密 PDF", "Open encrypted PDF")}
    testId="taoffice-pdf-password-dialog" initialFocus='[data-testid="taoffice-pdf-password"]'
    returnFocus={returnFocus} onCancel={() => { if (!request.current) onCancel(); }}
    footer={<>
      <Button data-testid="taoffice-pdf-password-cancel" disabled={busy} onClick={onCancel}>
        {label("取消", "Cancel")}
      </Button>
      <Button type="submit" form={form} variant="primary" data-testid="taoffice-pdf-unlock" busy={busy}>
        {label("打开", "Open")}
      </Button>
    </>}>
    <form id={form} onSubmit={(event) => void submit(event)}>
      <p className="break-words">{name}</p>
      <label className="flex flex-col gap-1">
        {label("文档密码", "Document password")}
        <input ref={input} type="password" autoComplete="off" required readOnly={busy}
          className="taomni-input w-full" data-testid="taoffice-pdf-password"
          aria-invalid={rejected || undefined} aria-describedby={rejected ? form + "-error" : undefined}
          onCompositionStart={() => { composing.current = true; }}
          onCompositionEnd={() => { composing.current = false; }}
          onKeyDown={(event) => {
            if (event.key !== "Enter") return;
            event.preventDefault();
            if (!composing.current && !event.nativeEvent.isComposing && event.nativeEvent.keyCode !== 229 && !event.repeat) {
              event.currentTarget.form?.requestSubmit();
            }
          }} />
      </label>
      {busy && <p role="status">{label("正在解锁…", "Unlocking…")}</p>}
      {rejected && !busy && <p role="alert" className="text-ui-danger" id={form + "-error"}
        data-testid="taoffice-pdf-password-status">
        {label("密码不正确，请重试。", "Incorrect password. Try again.")}
      </p>}
    </form>
  </Modal>;
}
