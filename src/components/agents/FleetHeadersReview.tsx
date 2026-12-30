import { useId, useRef, useState, type Ref } from "react";
import { useT } from "../../lib/i18n";
import { proof, type HeaderProof, type HeadersReview } from "../../lib/orchestration/languageHeaders";
import { recipeNames } from "../../lib/orchestration/workspaceJob";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

interface Draft {
  subscriber: string;
  names: string;
}

interface Fields {
  publicBox: Ref<HTMLInputElement>;
  multiple: boolean;
  renaming?: boolean;
  pair: boolean;
  pairAllowed: boolean;
  discovery?: { enabled: boolean; selected: boolean };
  choose: (mode: "single" | "pair" | "group" | "discover") => void;
  draft?: Draft;
  stale: boolean;
  eligible: boolean;
  agent: string;
  accepted: boolean;
  change: (next?: Draft) => void;
  consent: (checked: boolean) => void;
}

export function FleetHeadersFields({
  publicBox, multiple, pair, pairAllowed, choose, draft, stale, eligible, agent, accepted, change, consent, discovery, renaming,
}: Fields) {
  const t = useT();
  const hint = useId();
  const mode = useId();
  const error = useId();
  const invalid = !!draft?.names && !eligible;
  const singleHeader = (pairAllowed || pair) && <label className="flex min-h-6 items-center gap-2">
    <input data-testid="fleet-header-select" className={multiple ? "taomni-radio" : "taomni-checkbox"}
      type={multiple ? "radio" : "checkbox"} name={multiple ? mode : undefined}
      checked={pair} onChange={(event) => choose(event.target.checked ? "pair" : "single")} />
    {t("orchestration.headerSelect")}
  </label>;
  if (!multiple) return singleHeader;
  return <>
    <div role="radiogroup" aria-labelledby={mode} className="space-y-1">
      <p id={mode}>{t("orchestration.headersScope")}</p>
      <label className="flex min-h-6 items-center gap-2">
        <input data-testid="fleet-headers-source" type="radio" className="taomni-radio" name={mode}
          checked={!pair && !draft && !discovery?.selected} onChange={() => choose("single")} />
        {t("orchestration.headersSingle")}
      </label>
      {singleHeader}
      <label className="flex min-h-6 items-center gap-2">
        <input data-testid="fleet-headers-select" type="radio" className="taomni-radio" name={mode}
          checked={!!draft} disabled={stale} onChange={() => choose("group")} />
        {t(renaming ? "orchestration.headerRenameSelect" : "orchestration.headersSelect")}
      </label>
      {discovery && <label className="flex min-h-6 items-center gap-2">
        <input data-testid="fleet-discover-select" type="radio" className="taomni-radio" name={mode}
          checked={discovery.selected} disabled={!discovery.enabled} onChange={() => choose("discover")} />
        {t("orchestration.discoverSelect")}
      </label>}
    </div>
    {draft && (stale ? <p role="alert">{t("orchestration.jobChanged")}</p> : <>
      <label className="block">{t("orchestration.headersNames")}
        <textarea rows={4} maxLength={553} value={draft.names} className="taomni-input taomni-mono w-full resize-y"
          data-testid="fleet-headers-names" spellCheck={false} autoComplete="off" dir="ltr"
          aria-describedby={invalid ? hint + " " + error : hint} aria-invalid={invalid}
          onChange={(e) => change({ ...draft, names: e.target.value })} />
      </label>
      <p className="text-[var(--taomni-text-muted)]" id={hint}>{t("orchestration.headersOrder")}</p>
      {invalid && <p id={error} role="alert" data-testid="fleet-headers-invalid">{t(renaming ? "orchestration.headerRenameInvalid" : "orchestration.headersInvalid")}</p>}
      <label className="flex min-h-6 items-center gap-2">
        <input ref={publicBox} data-testid="fleet-headers-public" className="taomni-checkbox" type="checkbox"
          disabled={!eligible} checked={accepted} onChange={(e) => consent(e.target.checked)} />
        {t("orchestration.headersPublic", { agent })}
      </label>
    </>)}
  </>;
}

interface Decision {
  receipt: HeadersReview;
  settle: (checks: HeaderProof[] | null) => void;
}

export function useHeadersReview() {
  const [decision, setDecision] = useState<Decision>();
  const ask = (receipt: HeadersReview, signal: AbortSignal) => new Promise<HeaderProof[] | null>((resolve) => {
    let answered = false;
    function cancel() { settle(null); }
    function settle(checks: HeaderProof[] | null) {
      if (answered) return;
      answered = true;
      signal.removeEventListener("abort", cancel);
      setDecision(undefined);
      resolve(signal.aborted ? null : checks);
    }
    if (signal.aborted) return cancel();
    signal.addEventListener("abort", cancel, { once: true });
    setDecision({ receipt, settle });
  });
  return {
    ask,
    modal: decision && <HeadersDialog key={decision.receipt.review} {...decision} />,
  };
}

function HeadersDialog({ receipt, settle }: Decision) {
  const t = useT();
  const { taskId, runId, dispatchId, agentId, target } = receipt;
  const { members, manifestDigest } = target.headerSet;
  const { query } = target;
  const renaming = target.action === "lsp.rename";
  const [index, setIndex] = useState(0);
  const [checked, setChecked] = useState<HeaderProof[]>([]);
  const [share, setShare] = useState(false);
  const link = useRef<HTMLInputElement>(null);
  const member = members[index];
  const finished = checked.length === members.length;
  const navigate = (next: number) => {
    setIndex(next);
    link.current?.focus({ preventScroll: true });
  };
  const toggle = (consent: boolean) => {
    setShare(false);
    setChecked((rows) => {
      const next = rows.filter((row) => row.ordinal !== member.ordinal);
      if (consent) next.push(proof(member));
      return next.sort((a, b) => a.ordinal - b.ordinal);
    });
  };
  const cancel = () => settle(null);
  return <Modal title={t(renaming ? "orchestration.headerRenameReview" : "orchestration.headersReview")} testId="fleet-headers-review" size="wide"
    initialFocus='[data-testid="fleet-headers-review-cancel"]' onCancel={cancel} footer={<>
      <Button data-testid="fleet-headers-review-cancel" onClick={cancel}>{t("orchestration.batchCancel")}</Button>
      <Button data-testid="fleet-headers-review-confirm" variant="danger" disabled={!finished || !share}
        onClick={() => { if (finished && share) settle(checked); }}>{t(renaming ? "orchestration.headerRenameRun" : "orchestration.headersRun")}</Button>
    </>}>
    <div className="min-w-0 space-y-2 break-words">
      <p>{t("orchestration.headersAudience", {
        purpose: t(recipeNames[target.recipe]), agent: agentId, run: runId, task: taskId, dispatch: dispatchId ?? "",
      })}</p>
      <p className="break-all">{t("orchestration.headersSource", {
        path: target.relativePath, input: target.input, bytes: target.bytes,
      })}</p>
      <p className="break-all font-mono">{t("orchestration.headerSourceHash", { sha: target.sha256 })}</p>
      <p>{t("orchestration.headerSelected", {
        identifier: query.identifier, line: query.position.line + 1, column: query.position.character + 1,
      })}</p>
      {renaming && <p className="font-medium" data-testid="fleet-rename-proposal">
        {t("orchestration.headerRenameProposal", { original: query.identifier, replacement: query.replacement ?? "" })}
      </p>}
      <section className="space-y-2 rounded border border-[var(--taomni-card-border)] p-3">
        <div aria-live="polite" aria-atomic="true" data-testid="fleet-headers-member" className="space-y-2 break-all">
          <p className="font-medium">{t("orchestration.headersMember", {
            ordinal: member.ordinal, count: members.length, path: member.relativePath, input: member.input, bytes: member.bytes,
          })}</p>
          <p>{member.parent === 0 ? t("orchestration.headersRoot") : t("orchestration.headersParent", {
            parent: member.parent, path: members[member.parent - 1].relativePath,
          })}</p>
          <p className="font-mono">{t("orchestration.headerFileHash", { sha: member.sha256 })}</p>
        </div>
        <label className="flex min-h-6 items-center gap-2">
          <input ref={link} className="taomni-checkbox" data-testid="fleet-headers-ack" type="checkbox"
            checked={checked.some((item) => item.ordinal === member.ordinal)} onChange={(e) => toggle(e.target.checked)} />
          {t("orchestration.headersAck", { ordinal: member.ordinal })}
        </label>
        <div className="flex flex-wrap items-center gap-2">
          <Button data-testid="fleet-headers-prev" disabled={!index}
            onClick={() => navigate(index - 1)}>{t("orchestration.headersPrev")}</Button>
          <Button data-testid="fleet-headers-next" disabled={index + 1 === members.length}
            onClick={() => navigate(index + 1)}>{t("orchestration.headersNext")}</Button>
          <p role="status">{t("orchestration.headersProgress", { checked: checked.length, count: members.length })}</p>
        </div>
      </section>
      <p className="break-all font-mono">{t("orchestration.headersManifest", { digest: manifestDigest })}</p>
      <p className="break-all font-mono">{t("orchestration.headersCommits", { base: target.base, head: target.head })}</p>
      <p className="break-all font-mono">{[target.program, ...target.args].join(" ")}</p>
      <p>{t("orchestration.headersLimit", { expires: new Date(receipt.expiresAtMs).toLocaleTimeString() })}</p>
      {!finished && <p>{t(renaming ? "orchestration.headerRenamePending" : "orchestration.headersPending")}</p>}
      <label className="flex min-h-6 items-center gap-2">
        <input data-testid="fleet-headers-share" className="taomni-checkbox" type="checkbox" disabled={!finished}
          checked={share} onChange={(e) => setShare(e.target.checked)} />
        {t(renaming ? "orchestration.headerRenameShare" : "orchestration.headersShare", { agent: agentId })}
      </label>
    </div>
  </Modal>;
}
