import { useT } from "../../../lib/i18n";
import type { Dataset, Space, StorageStatus } from "../../../lib/storage";
import { projectName } from "../../../lib/storageSummary";
import { Button } from "../../ui/Button";
import { ProjectRecovery } from "./ProjectRecovery";
import type { Task } from "./StoragePanel";

type Props = { item: Dataset | Space; status: StorageStatus };

export function Jump({ item, status, jump }: Props & { jump: (connection: string, id: string) => void }) {
  const t = useT();
  return <div className="flex flex-wrap items-center gap-2">
    <span>{t("centralStorage.boundElsewhere")} · {projectName(t, status, item)}</span>
    <Button variant="link" data-testid="storage-go-to-binding" onClick={() => jump(item.connection, item.id)}>
      {t("centralStorage.goTo")}
    </Button>
  </div>;
}

export function Recovery({ item, status, run, disabled }: Props & { run: Task; disabled: boolean }) {
  const t = useT();
  const store = status.stores?.find((s) => s.id === item.managed && s.connection === item.connection && s.bound);
  return <div className="flex flex-wrap items-center gap-2">
    <span>{t(item.managed ? "centralStorage.managed" : "centralStorage.independent")}
      {item.managed && " · " + t("centralStorage.sharedName") + " " + item.managed.slice(0, 8)}</span>
    {item.managed && !store ? <p className="text-ui-warning">{t("centralStorage.missingAccess")}</p> :
      <ProjectRecovery key={item.id + "/" + item.managed} {...{ item, run, disabled }} />}
  </div>;
}

export function BindingInfo({ item, status }: Props) {
  const t = useT();
  return <div className="w-full select-text break-all text-[var(--taomni-text-muted)]">
    <p>{t("centralStorage.storedId")} · {item.id}</p>
    <p>{t("centralStorage.boundLocation")} · {item.folder || t("centralStorage.home")}</p>
    {item.folder && <p>{t("centralStorage.locationUnknown")}</p>}
    {item.managed && <>
      <p>{t("centralStorage.sharedName")} · {item.managed}</p>
      <p>{t("centralStorage.sharedScope")}</p>
      {[...status.spaces, ...(status.datasets ?? [])].filter((v) => v.connection === item.connection && v.managed === item.managed)
        .map((v) => <p key={v.id}>{t("centralStorage." + ("kind" in v ? v.kind : "files"))} · {v.id}</p>)}
    </>}
  </div>;
}
