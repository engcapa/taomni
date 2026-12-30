import { useState, type Ref } from "react";
import { useT } from "../../lib/i18n";
import type { PublicHashTarget, PublicSetTarget } from "../../lib/orchestration/databaseSession";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";

interface Selection {
  target: string;
  fields: string[];
  public: boolean;
}

// The owner acknowledges each registered hash field or set member.
// The existing hash signature is preserved. A target change, route
// change or lost task identity cancels the whole ordered selection.
export function useHashConsent(hash: PublicHashTarget | undefined, task: OrchestrationTask,
  first: Ref<HTMLInputElement>, disabled: boolean, set?: PublicSetTarget) {
  const t = useT();
  const [selection, setSelection] = useState<Selection>();
  const reset = () => setSelection(undefined);
  if ((!hash && !set) || (hash && set)) return { controls: null, ready: false, reset };
  const names = set ? set.redis.publicSet.members : hash!.redis.publicHash.fields;
  const ref = JSON.stringify([set ? "set" : "hash", set?.targetRef ?? hash?.targetRef, names, task.id, task.agentId,
    task.activeDispatchId, task.revision]);
  const current = selection?.target === ref ? selection : undefined;
  const checked = current?.fields ?? [];
  const complete = names.length === checked.length && names.every((name, i) => name === checked[i]);
  const ready = complete && current?.public === true;
  const controls = <fieldset className="min-w-0 space-y-2" disabled={disabled}>
    <legend className="font-medium">{t(set ? "orchestration.redisSetMembers" : "orchestration.redisHashFields")}</legend>
    <p data-testid={set ? "fleet-redis-set-hint" : "fleet-redis-hash-hint"} className="break-words text-[var(--taomni-text-muted)]">
      {t(set ? "orchestration.redisSetPublicHint" : "orchestration.redisHashPublicHint")}
    </p>
    <div data-testid={set ? "fleet-redis-set-members" : "fleet-redis-hash-fields"} className="space-y-1">
      {names.map((name, index) => <label key={name} className="flex min-h-6 items-center gap-2 break-all font-mono">
        <input ref={index === 0 ? first : undefined} type="checkbox" className="taomni-checkbox"
          value={name} checked={checked.includes(name)} onChange={(event) => {
            const include = event.target.checked;
            setSelection({ target: ref, public: false,
              fields: names.filter((field) => field === name ? include : checked.includes(field)) });
          }} />
        {name}
      </label>)}
    </div>
    <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" data-testid={set ? "fleet-redis-set-consent" : "fleet-redis-hash-consent"}
        disabled={!complete} checked={ready} onChange={(event) => setSelection({
          target: ref, fields: checked, public: event.target.checked,
        })} />
      {t(set ? "orchestration.redisSetPublic" : "orchestration.redisHashPublic", { task: task.id, agent: task.agentId })}
    </label>
  </fieldset>;
  return { controls, ready, reset };
}
