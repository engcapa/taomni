import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { validNextQuestion, type GeminiResult } from "../../lib/orchestration/geminiReview";
import { Button } from "../ui/Button";
import { usd } from "./budgetPeriod";

export interface Followup {
  question: string;
  current: () => boolean;
}

export function FleetGeminiFollowup({ answer, decide }: {
  answer: GeminiResult;
  decide: (next: Followup) => Promise<void>;
}) {
  const t = useT();
  const [question, setQuestion] = useState("");
  const [share, setShare] = useState(false);
  const [cost, setCost] = useState(false);
  const text = useRef<HTMLTextAreaElement>(null);
  const control = useRef<HTMLButtonElement>(null);
  const allow = useRef<HTMLInputElement>(null);
  const price = useRef<HTMLInputElement>(null);
  const revision = useRef(0);
  const valid = validNextQuestion(question, answer);

  function edit(value: string) {
    revision.current++;
    setShare(false);
    setCost(false);
    setQuestion(value);
  }

  useEffect(() => {
    const hide = () => { if (document.hidden) edit(""); };
    document.addEventListener("visibilitychange", hide);
    return () => {
      revision.current++;
      document.removeEventListener("visibilitychange", hide);
    };
  }, []);

  async function review() {
    if (!valid || !share || !cost || document.hidden) return;
    const saved = revision.current;
    await decide({
      question,
      current: () => !document.hidden && revision.current === saved && text.current?.value === question
        && !!price.current?.checked && !!allow.current?.checked,
    });
    if (revision.current === saved && !document.hidden) control.current?.focus({ preventScroll: true });
  }

  if (!answer.dialog) return null;
  const amount = usd(answer.dialog.limitNano);
  return <fieldset className="min-w-0 space-y-2 break-words" data-testid="fleet-gemini-followup">
    <legend className="font-medium">{t("orchestration.geminiNext")}</legend>
    <p>{t("orchestration.geminiNextHint", { time: new Date(answer.expiresAtMs).toLocaleTimeString() })}</p>
    <pre className="max-h-40 overflow-auto whitespace-pre-wrap break-all rounded bg-[var(--taomni-bg)] p-2"
      data-testid="fleet-gemini-prompt" dir="auto" tabIndex={0} aria-label={t("orchestration.geminiPrompt")}>
      {answer.dialog.prompt}
    </pre>
    <label className="block space-y-1">
      {t("orchestration.geminiQuestion")}
      <textarea ref={text} data-testid="fleet-gemini-question" className="taomni-input w-full resize-y"
        autoComplete="off" spellCheck={false} rows={3} maxLength={4097} value={question}
        aria-invalid={!!question && !valid} onChange={(event) => edit(event.currentTarget.value)} />
    </label>
    {question && !valid && <p data-testid="fleet-gemini-invalid" role="alert">{t("orchestration.geminiNextInvalid")}</p>}
    <label className="flex min-h-6 items-center gap-2">
      <input className="taomni-checkbox" type="checkbox" ref={allow} data-testid="fleet-gemini-share"
        checked={share} disabled={!valid} onChange={(event) => { revision.current++; setShare(event.target.checked); }} />
      {t("orchestration.geminiSharePair", { account: answer.accountAlias, model: answer.model })}
    </label>
    <label className="flex min-h-6 items-center gap-2">
      <input className="taomni-checkbox" type="checkbox" ref={price} data-testid="fleet-gemini-price"
        checked={cost} disabled={!valid} onChange={(event) => { revision.current++; setCost(event.target.checked); }} />
      {t("orchestration.geminiNextLimit", { amount })}
    </label>
    <div className="flex flex-wrap gap-2">
      <Button ref={control} data-testid="fleet-gemini-prepare" disabled={!valid || !share || !cost}
        onClick={() => void review()}>{t("orchestration.geminiPrepare")}</Button>
      <Button variant="ghost" data-testid="fleet-gemini-clear" disabled={!question} onClick={() => {
        edit("");
        text.current?.focus({ preventScroll: true });
      }}>{t("orchestration.geminiClear")}</Button>
    </div>
  </fieldset>;
}
