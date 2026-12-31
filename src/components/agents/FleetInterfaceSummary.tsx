import { useId } from "react";
import { getLocale, useT } from "../../lib/i18n";
import {
  InterfaceFailure, interfaces, interfaceStates, type InterfaceCounts, type InterfaceProblem,
} from "../../lib/orchestration/interfaceSummary";
import { Button } from "../ui/Button";
import {
  useInventoryOwner, useOwnerInventory, type InventoryPanelProps, type OwnerInventoryApi,
} from "./useOwnerInventory";

type Props = { generation: string; disabled: boolean };
type Notice = InterfaceProblem | "interfacesCancelled" | "interfacesCleared";
const api: OwnerInventoryApi<"nettools.interface_summary", InterfaceCounts, Notice> = {
  ...interfaces,
  expired: "interfacesExpired",
  unavailable: "interfacesUnavailable",
  cancelled: "interfacesCancelled",
  failure: (error) => error instanceof InterfaceFailure ? error.problem : "interfacesUnavailable",
};

const administrative = ["enabled", "disabled"] as const;
const labels = {
  enabled: "interfacesEnabled",
  disabled: "interfacesDisabled",
  up: "interfacesUp",
  down: "interfacesDown",
  lowerLayerDown: "interfacesLowerDown",
  dormant: "interfacesDormant",
  testing: "interfacesTesting",
  notPresent: "interfacesNotPresent",
  unknown: "interfacesUnknown",
} as const;

function Totals({ counts, fields }: { counts: InterfaceCounts; fields: readonly (keyof InterfaceCounts)[] }) {
  const t = useT();
  return (
    <dl className="space-y-1">
      {fields.map((key) => (
        <div key={key} data-counter={key} className="flex flex-wrap justify-between gap-x-3">
          <dt>{t(`orchestration.${labels[key]}`)}</dt>
          <dd className="taomni-mono">{counts[key].toLocaleString(getLocale())}</dd>
        </div>
      ))}
    </dl>
  );
}

export function FleetInterfaceSummary({ generation, disabled }: Props) {
  const owner = useInventoryOwner(generation, api.action);
  if (!owner) return null;
  return <Panel key={owner.epoch + "/" + owner.subscriptionId} {...owner} disabled={disabled} />;
}

function Panel(props: InventoryPanelProps) {
  const t = useT();
  const hint = useId();
  const { disabled } = props;
  const { view, review, stop, clear, start, reset } = useOwnerInventory(props, api, {
    title: t("orchestration.interfacesConsentTitle"),
    message: t("orchestration.interfacesConsent"),
    confirmLabel: t("orchestration.interfacesConfirm"),
  });

  return (
    <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3">
      <h3 className="font-medium text-[var(--taomni-text)]">{t("orchestration.interfacesTitle")}</h3>
      <p id={hint} className="text-[var(--taomni-text-muted)]" data-testid="fleet-net-scope">
        {t("orchestration.interfacesDescription")}
      </p>
      <div className="flex flex-wrap items-center gap-2">
        <Button ref={review} data-testid="fleet-net-review" aria-describedby={hint}
          busy={view.state === "preparing" || view.state === "reading"}
          disabled={disabled || view.state !== "idle"} onClick={() => void start()}>
          {t("orchestration.interfacesReview")}
        </Button>
        {(view.state === "preparing" || view.state === "reading") && (
          <Button ref={stop} data-testid="fleet-net-stop" onClick={() => reset("interfacesCancelled")}>
            {t("orchestration.interfacesCancel")}
          </Button>
        )}
        {view.state === "visible" && (
          <Button ref={clear} data-testid="fleet-net-clear" onClick={() => reset("interfacesCleared")}>
            {t("orchestration.interfacesClear")}
          </Button>
        )}
      </div>
      {view.state === "preparing" && <p role="status">{t("orchestration.interfacesPreparing")}</p>}
      {view.state === "reading" && <p role="status">{t("orchestration.interfacesReading")}</p>}
      {view.state === "idle" && view.notice && (
        <p role="status" className="select-text" data-testid="fleet-net-status">
          {t(`orchestration.${view.notice}`)}
        </p>
      )}
      {view.state === "visible" && (
        <div data-testid="fleet-net-totals" className="space-y-2 select-text" aria-live="polite">
          <p>{t("orchestration.interfacesSnapshot")}</p>
          <Totals counts={view.data} fields={administrative} />
          {view.data.enabled === 0 ? (
            <p>{t(view.data.disabled === 0 ? "orchestration.interfacesEmpty" : "orchestration.interfacesDisabledOnly")}</p>
          ) : (
            <div data-testid="fleet-net-operational" className="space-y-1">
              <h4 className="font-medium">{t("orchestration.interfacesOperational")}</h4>
              <Totals counts={view.data} fields={interfaceStates} />
            </div>
          )}
        </div>
      )}
    </section>
  );
}
