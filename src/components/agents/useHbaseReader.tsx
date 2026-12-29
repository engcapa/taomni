import { useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { validReaderToken } from "../../lib/orchestration/databaseSession";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

interface Pending {
  signal: AbortSignal;
  opener: HTMLButtonElement | null;
  server: string;
  cell: string;
  digest: string;
  binding: string;
  finish: (token: string | null) => void;
}

function ReaderToken({ current }: { current: Pending }) {
  const t = useT();
  const secret = useRef<HTMLInputElement>(null);
  const [valid, setValid] = useState<boolean>();
  const deciding = useRef(false);
  async function cancel() {
    if (deciding.current || current.signal.aborted) return;
    deciding.current = true;
    try {
      if (secret.current?.value && !await confirmAppDialog({
        title: t("orchestration.hbaseSetupTitle"), message: t("orchestration.hbaseDiscard"),
        signal: current.signal, danger: true, confirmLabel: t("orchestration.hbaseDiscardAction"),
      })) {
        if (!current.signal.aborted) secret.current?.focus();
        return;
      }
      if (secret.current) secret.current.value = "";
      current.finish(null);
    } finally {
      deciding.current = false;
    }
  }
  function submit() {
    const input = secret.current;
    if (!input || deciding.current || current.signal.aborted || !validReaderToken(input.value)) return;
    const token = input.value;
    input.value = "";
    current.finish(token);
  }
  return <Modal testId="fleet-hbase-setup" title={t("orchestration.hbaseSetupTitle")}
    closeLabel={t("orchestration.settingsClose")} initialFocus='[data-testid="fleet-hbase-token"]'
    dismissOnBackdrop={false} returnFocus={current.opener} onCancel={() => void cancel()}
    footer={<div className="flex flex-wrap justify-end gap-2">
      <Button data-testid="fleet-hbase-dismiss" onClick={() => void cancel()}>
        {t("orchestration.recoveryCancel")}
      </Button>
      <Button data-testid="fleet-hbase-bind" variant="primary" disabled={!valid} onClick={submit}>
        {t("orchestration.hbaseSave")}
      </Button>
    </div>}>
    <div className="space-y-3 text-ui-body">
      <p>{t("orchestration.hbaseSetup")}</p>
      <dl className="space-y-1 break-all">
        <dt>{t("orchestration.dbServer")}</dt>
        <dd>{current.server}</dd>
        <dt>{t("orchestration.hbaseCell")}</dt>
        <dd className="font-mono">{current.cell}</dd>
        <dt>{t("orchestration.hbaseScope")}</dt>
        <dd className="font-mono">{current.digest}</dd>
        <dt>{t("orchestration.hbaseBinding")}</dt>
        <dd className="font-mono">{current.binding}</dd>
      </dl>
      <label className="block">
        {t("orchestration.hbaseToken")}
        <input type="password" className="taomni-input mt-1 w-full" autoComplete="new-password" spellCheck={false}
          ref={secret} data-testid="fleet-hbase-token" aria-invalid={valid === false}
          onKeyDown={(event) => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229
              || event.repeat || event.altKey || event.metaKey || event.ctrlKey || event.shiftKey) return;
            event.preventDefault();
            submit();
          }}
          onChange={(event) => setValid(validReaderToken(event.currentTarget.value))} />
      </label>
      {valid === false && <p role="alert" data-testid="fleet-hbase-format">{t("orchestration.hbaseFormat")}</p>}
    </div>
  </Modal>;
}

// Vault transitions, task changes and the original review deadline all
// terminate the same prompt. The component never stores a token in state.
export function useHbaseReader() {
  const [current, setCurrent] = useState<Pending>();
  function ask(signal: AbortSignal, details: Omit<Pending, "finish" | "signal">) {
    return new Promise<string | null>((resolve) => {
      if (signal.aborted) return resolve(null);
      let settled = false;
      const cancel = () => finish(null);
      function finish(value: string | null) {
        if (settled) return;
        settled = true;
        signal.removeEventListener("abort", cancel);
        setCurrent(undefined);
        resolve(value);
      }
      signal.addEventListener("abort", cancel, { once: true });
      setCurrent({ ...details, signal, finish });
    });
  }
  return { ask, dialog: current && <ReaderToken current={current} /> };
}
