import { useState, type Ref } from "react";
import { useT } from "../../lib/i18n";
import type { ForeignKeyTarget } from "../../lib/orchestration/databaseSession";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";

interface Selection {
  signature: string;
  columns: string[];
  approved: boolean;
}

export function foreignKeyPairs(target: ForeignKeyTarget) {
  const key = target.foreignKey;
  return target.columns.map((column, i) => [
    target.schema + "." + target.table + "." + column,
    target.schema + "." + key.table + "." + key.columns[i],
  ].join(" → "));
}

// Changing a pair, route or owner discards the entire decision. The
// registered ordering is fixed, even when checked in a different order.
export function useForeignKeyConsent(target: ForeignKeyTarget | undefined, task: OrchestrationTask,
  first: Ref<HTMLInputElement>, disabled: boolean) {
  const t = useT();
  const [choice, setChoice] = useState<Selection>();
  const reset = () => setChoice(undefined);
  if (!target) return { controls: null, ready: false, reset };
  const key = target.foreignKey;
  const pairs = foreignKeyPairs(target);
  const signature = JSON.stringify([task.id, task.runId, task.agentId, task.activeDispatchId, task.revision,
    target.targetRef, key, target.columns, pairs]);
  const current = choice?.signature === signature ? choice : undefined;
  const selected = current?.columns ?? [];
  const all = selected.length === pairs.length && pairs.every((pair, i) => selected[i] === pair);
  const ready = all && current?.approved === true;
  const controls = <fieldset disabled={disabled} className="min-w-0 space-y-2">
    <legend className="font-medium">{t("orchestration.pgForeignKeyOrder")}</legend>
    <p className="whitespace-pre-line break-all font-mono" data-testid="fleet-pg-fk-objects">
      {t("orchestration.pgForeignKeyObjects", {
        source: target.table, target: key.table, constraint: key.name, sourceOid: key.sourceOid,
        targetOid: key.targetOid, constraintOid: key.constraintOid, digest: target.targetRef,
      })}
    </p>
    <div className="space-y-1" data-testid="fleet-pg-fk-pairs">
      {pairs.map((pair, index) => <label key={pair} className="flex min-h-6 items-start gap-2 break-all font-mono">
        <input ref={index === 0 ? first : undefined} type="checkbox" className="taomni-checkbox"
          value={pair} checked={selected.includes(pair)} onChange={(event) => {
            const include = event.target.checked;
            const columns = pairs.filter((other) => other === pair ? include : selected.includes(other));
            setChoice({ signature, columns, approved: false });
          }} />
        {pair}
      </label>)}
    </div>
    <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" data-testid="fleet-pg-fk-consent" className="taomni-checkbox"
        disabled={!all} checked={ready} onChange={(event) => setChoice({
          signature, columns: selected, approved: event.target.checked,
        })} />
      {t("orchestration.pgForeignKeyBoth", { task: task.id, agent: task.agentId })}
    </label>
  </fieldset>;
  return { controls, ready, reset };
}
