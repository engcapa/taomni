import { useState } from "react";
import { useT } from "../../lib/i18n";
import { availableMessages, type MailResults, type MessageChoice } from "../../lib/orchestration/personalMail";
import { ThemedSelect } from "../ThemedSelect";
import { Button } from "../ui/Button";

export function FleetPersonalMessage({ results, disabled, decide }: {
  results: MailResults;
  disabled: boolean;
  decide: (message: MessageChoice) => void;
}) {
  const t = useT();
  const [choice, setChoice] = useState("");
  const options = availableMessages(results);
  if (options.length === 0) return <p>{t("orchestration.personalNoneAvailable")}</p>;
  const selected = options.find((item) => item.messageRef === choice);
  const label = t("orchestration.personalAvailable");
  const choices = [{ label: t("orchestration.personalChooseMessage"), value: "" },
    ...options.map((item) => ({ label: item.subject, value: item.messageRef }))];
  return <div className="min-w-0 space-y-2">
    {choices.length > 12 ? <>
      <p>{label}</p>
      <ThemedSelect className="w-full" label={label} disabled={disabled} testId="fleet-personal-message"
        options={choices} value={choice} onChange={setChoice} />
    </> : <label className="block">{label}
      <select className="taomni-input w-full" data-testid="fleet-personal-message" disabled={disabled} value={choice}
        onChange={(event) => setChoice(event.target.value)}>
        {choices.map(({ label, value }) => <option value={value} key={value}>{label}</option>)}
      </select>
    </label>}
    <Button data-testid="fleet-personal-read" disabled={!selected || disabled}
      onClick={() => { if (selected) decide(selected); }}>{t("orchestration.personalRead")}</Button>
  </div>;
}
