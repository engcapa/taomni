import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";

const labels = {
  recorded: "cliReceiptRecorded",
  unresolved: "cliReceiptUnresolved",
  unavailable: "cliReceiptUnknown",
} as const;
type Receipt = { generation: string; requestId: string; state: keyof typeof labels };

export function FleetCliHistory({ generation, disabled }: { generation: string; disabled: boolean }) {
  const t = useT();
  const [requestId, setRequestId] = useState("");
  const [state, setState] = useState<keyof typeof labels | "waiting" | "idle" | "error">("idle");
  const live = useRef(false);
  const pending = useRef(false);
  const valid = /^(?!--)[A-Za-z0-9_.:-]{1,128}$/.test(requestId);
  const invalid = !!requestId && !valid;
  const busy = state === "waiting";
  useEffect(() => {
    live.current = true;
    return () => { live.current = false; };
  }, []);

  async function inspect() {
    const current = () => {
      const view = useOrchestrationStore.getState();
      return live.current && view.connected && view.generation === generation && view.windowLabel === "main";
    };
    if (!valid || disabled || pending.current || !current()) return;
    pending.current = true;
    setState("waiting");
    try {
      const reply = await invoke<Receipt>("orchestration_cli_receipt", { generation, requestId });
      if (!current()) return;
      if (reply?.requestId !== requestId || reply.generation !== generation
        || typeof reply.state !== "string" || !Object.hasOwn(labels, reply.state)) {
        setState("error");
        return;
      }
      setState(reply.state);
    } catch {
      if (current()) setState("error");
    } finally {
      pending.current = false;
    }
  }

  return <div className="space-y-1">
    <div className="flex flex-wrap items-end gap-2">
      <label className="min-w-0 flex-1">{t("orchestration.cliReceiptId")}
        <input className="taomni-input w-full" data-testid="fleet-cli-receipt-id" value={requestId}
          spellCheck={false} autoComplete="off" aria-invalid={invalid} aria-describedby="fleet-cli-receipt-status"
          disabled={disabled || busy}
          onChange={(e) => { setRequestId(e.target.value); setState("idle"); }}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing || e.keyCode === 229) return;
            if (e.key === "Enter" && !e.repeat) { e.preventDefault(); void inspect(); }
            if (e.key === "Escape" && requestId) {
              e.stopPropagation();
              setRequestId("");
              setState("idle");
            }
          }} />
      </label>
      <Button data-testid="fleet-cli-receipt-check" busy={busy} disabled={disabled || busy || !valid}
        onClick={() => void inspect()}>{t("orchestration.cliReceiptCheck")}</Button>
    </div>
    <p id="fleet-cli-receipt-status" data-testid="fleet-cli-receipt-status"
      role={invalid || state === "error" ? "alert" : "status"}>
      {t(invalid ? "orchestration.cliReceiptInvalid" : state === "idle" ? "orchestration.cliReceiptHint"
        : state === "waiting" ? "orchestration.cliReceiptWaiting" : state === "error" ? "orchestration.cliReceiptFailed"
        : `orchestration.${labels[state]}`)}
    </p>
  </div>;
}
