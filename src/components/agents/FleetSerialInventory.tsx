import { useId } from "react";
import { useT } from "../../lib/i18n";
import {
  cancelSerial, compareSerial, listSerial, reviewSerial, SerialFailure, type SerialProblem,
} from "../../lib/orchestration/serialInventory";
import { Button } from "../ui/Button";
import {
  useInventoryOwner, useOwnerInventory, type InventoryPanelProps, type OwnerInventoryApi,
} from "./useOwnerInventory";

type Props = { generation: string; disabled: boolean };
type Notice = SerialProblem | "serialCancelled" | "serialCleared";
const api: OwnerInventoryApi<"serial.list", string[], Notice> = {
  action: "serial.list",
  review: reviewSerial,
  disclose: listSerial,
  compare: compareSerial,
  cancel: cancelSerial,
  expired: "serialExpired",
  unavailable: "serialUnavailable",
  cancelled: "serialCancelled",
  failure: (error) => error instanceof SerialFailure ? error.problem : "serialUnavailable",
};

export function FleetSerialInventory({ generation, disabled }: Props) {
  const owner = useInventoryOwner(generation, api.action);
  if (!owner) return null;
  return <Panel key={owner.epoch + "/" + owner.subscriptionId} {...owner} disabled={disabled} />;
}

function Panel(props: InventoryPanelProps) {
  const t = useT();
  const hint = useId();
  const { disabled } = props;
  const { view, review, stop, clear, start, reset } = useOwnerInventory(props, api, {
    title: t("orchestration.serialConsentTitle"),
    message: t("orchestration.serialConsent"),
    confirmLabel: t("orchestration.serialConfirm"),
  });

  return (
    <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3">
      <h3 className="font-medium text-[var(--taomni-text)]">{t("orchestration.serialTitle")}</h3>
      <p id={hint} className="text-[var(--taomni-text-muted)]" data-testid="fleet-serial-scope">
        {t("orchestration.serialDescription")}
      </p>
      <div className="flex flex-wrap items-center gap-2">
        <Button ref={review} data-testid="fleet-serial-review" aria-describedby={hint}
          busy={view.state === "preparing" || view.state === "reading"}
          disabled={disabled || view.state !== "idle"} onClick={() => void start()}>
          {t("orchestration.serialReview")}
        </Button>
        {(view.state === "preparing" || view.state === "reading") && (
          <Button ref={stop} data-testid="fleet-serial-cancel" onClick={() => reset("serialCancelled")}>
            {t("orchestration.serialCancel")}
          </Button>
        )}
        {view.state === "visible" && (
          <Button ref={clear} data-testid="fleet-serial-clear" onClick={() => reset("serialCleared")}>
            {t("orchestration.serialClear")}
          </Button>
        )}
      </div>
      {view.state === "preparing" && <p role="status">{t("orchestration.serialPreparing")}</p>}
      {view.state === "reading" && <p role="status">{t("orchestration.serialReading")}</p>}
      {view.state === "idle" && view.notice && (
        <p role="status" className="select-text" data-testid="fleet-serial-status">
          {t(`orchestration.${view.notice}`)}
        </p>
      )}
      {view.state === "visible" && (
        <div data-testid="fleet-serial-names" className="space-y-1 select-text break-all" aria-live="polite">
          <p>{t("orchestration.serialSnapshot")}</p>
          {view.data.length === 0 ? <p>{t("orchestration.serialEmpty")}</p> :
            <ul className="taomni-mono space-y-1">
              {view.data.map((name) => <li key={name}><bdi>{name}</bdi></li>)}
            </ul>}
        </div>
      )}
    </section>
  );
}
