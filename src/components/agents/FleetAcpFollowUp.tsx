import { useId, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { validFollowUp, type OfflineAnswer } from "../../lib/orchestration/acpOutput";
import type { Selection } from "../../lib/orchestration/acpTurnFile";
import { FleetAcpTurnFile, useTurnSelection } from "./FleetAcpTurnFile";
import { Button } from "../ui/Button";

export type FollowDraft = { text: string; current: () => boolean; submit: () => boolean; file?: Selection };

export function FleetAcpFollowUp({ decide, answer, allowFile, series, workspace, cancel }: {
  decide: (draft: FollowDraft) => Promise<void>;
  answer: OfflineAnswer;
  allowFile: boolean;
  series: boolean;
  workspace: boolean;
  cancel: () => void;
}) {
  const t = useT();
  const original = answer.conversation?.original;
  const [text, setText] = useState("");
  const [agreed, setAgreed] = useState(false);
  const [reuse, setReuse] = useState(false);
  const reuseConsent = useRef<HTMLInputElement>(null);
  const errorId = useId();
  const input = useRef<HTMLInputElement>(null);
  const consent = useRef<HTMLInputElement>(null);
  const submit = useRef<HTMLButtonElement>(null);
  const serial = useRef(0);
  const valid = validFollowUp(text);

  const file = useTurnSelection(answer, allowFile, series, workspace, () => {
    serial.current++;
    cancel();
    setAgreed(false);
    setReuse(false);
  });
  const blocked = !file.complete || file.busy || file.expired || !valid
    || !agreed || (!!original && !reuse) || (!!(file.preview || file.prior) && !file.approved)
    || (file.needsRetention && !file.retained);

  function edit(value: string) {
    serial.current++;
    setText(value);
    setAgreed(false);
    setReuse(false);
    file.reset();
  }

  async function review() {
    if (blocked) return;
    const version = serial.current;
    const current = () => serial.current === version && input.current?.value === text && consent.current?.checked === true
      && (!original || reuseConsent.current?.checked === true) && file.current();
    await decide({ text, current, submit: file.submit, file: file.preview });
    if (current() && !document.hidden && document.activeElement === document.body) submit.current?.focus({ preventScroll: true });
  }

  return <div className="space-y-2 border-t border-[var(--taomni-card-border)] pt-2">
    <label className="block space-y-1">
      {t("orchestration.followText")}
      <input className="taomni-input w-full" data-testid="fleet-follow-text" ref={input} autoComplete="off"
        aria-describedby={text && !valid ? errorId : undefined}
        spellCheck={false} disabled={file.busy} value={text} onChange={(e) => edit(e.target.value)} aria-invalid={!!text && !valid} />
    </label>
    <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-follow-hint">{t("orchestration.followHint")}</p>
    {text && !valid && <p id={errorId} role="alert" data-testid="fleet-follow-invalid">{t("orchestration.followInvalid")}</p>}
    {allowFile && <FleetAcpTurnFile selection={file} valid={valid} />}
    {original && <label className="flex min-h-6 items-center gap-2">
      <input ref={reuseConsent} type="checkbox" className="taomni-checkbox" data-testid="fleet-follow-reuse"
        checked={reuse} disabled={!valid || file.busy} onChange={(e) => { serial.current++; setReuse(e.target.checked); }} />
      {t("orchestration.followReuse")}
    </label>}
    <label className="flex min-h-6 items-center gap-2">
      <input ref={consent} type="checkbox" className="taomni-checkbox" data-testid="fleet-follow-consent"
        checked={agreed} disabled={!valid || file.busy} onChange={(e) => { serial.current++; setAgreed(e.target.checked); }} />
      {t(file.preview ? "orchestration.turnFileQuestion" : "orchestration.followConsent")}
    </label>
    <div className="flex flex-wrap gap-2">
      <Button ref={submit} data-testid="fleet-follow-review" disabled={blocked} onClick={() => void review()}>
        {t("orchestration.followAction")}
      </Button>
      <Button variant="ghost" data-testid="fleet-follow-clear" disabled={!text && !file.preview && !file.busy}
        onClick={() => {
          if (file.preview || file.busy) file.clear();
          edit("");
          input.current?.focus();
        }}>{t("orchestration.followClear")}</Button>
    </div>
  </div>;
}
