import { useId, useState } from "react";
import { useT } from "../../lib/i18n";
import { languageQuery, rename, type LanguageAction, type TokenDraft } from "../../lib/orchestration/languageJob";

interface Props {
  action: LanguageAction;
  value: TokenDraft;
  onChange: (draft: TokenDraft) => void;
}

export function FleetLanguageFields({ action, value, onChange }: Props) {
  const t = useT();
  const hint = useId();
  const [clamped, setClamped] = useState(false);
  const edited = Object.values(value).some(Boolean);
  const valid = !!languageQuery(action, value);
  const update = (key: keyof TokenDraft, text: string) => {
    setClamped(false);
    onChange({ ...value, [key]: text });
  };
  const clamp = (key: "line" | "column") => {
    if (!value[key]) return;
    const next = String(Math.max(1, Math.min(8192, Math.trunc(Number(value[key])))));
    if (next !== value[key]) {
      update(key, next);
      setClamped(true);
    }
  };
  return <div className="min-w-0 space-y-2">
    <div className="grid grid-cols-2 gap-2">
      <label className="min-w-0">{t("orchestration.languageLine")}
        <input data-testid="fleet-language-line" type="number" inputMode="numeric" className="taomni-input w-full"
          min={1} max={8192} step={1} value={value.line} autoComplete="off" aria-describedby={hint}
          onChange={(e) => update("line", e.target.value)} onBlur={() => clamp("line")} />
      </label>
      <label className="min-w-0">{t("orchestration.languageColumn")}
        <input data-testid="fleet-language-column" type="number" inputMode="numeric" className="taomni-input w-full"
          min={1} max={8192} step={1} value={value.column} autoComplete="off" aria-describedby={hint}
          onChange={(e) => update("column", e.target.value)} onBlur={() => clamp("column")} />
      </label>
    </div>
    <label className="block">{t("orchestration.languageIdentifier")}
      <input data-testid="fleet-language-identifier" type="text" dir="ltr" className="taomni-input w-full"
        maxLength={64} spellCheck={false} autoComplete="off" value={value.identifier} aria-describedby={hint}
        onChange={(e) => update("identifier", e.target.value)} />
    </label>
    {action === rename && <label className="block">{t("orchestration.languageReplacement")}
      <input data-testid="fleet-language-replacement" type="text" dir="ltr" className="taomni-input w-full"
        maxLength={64} spellCheck={false} autoComplete="off" value={value.replacement} aria-describedby={hint}
        onChange={(e) => update("replacement", e.target.value)} />
    </label>}
    <p id={hint} data-testid="fleet-language-hint" role={clamped ? "alert" : undefined}>
      {clamped && t("orchestration.languageClamp") + " "}
      {t("orchestration.languageCoordinates")}
      {edited && !valid && " " + t("orchestration.languageInvalid")}
    </p>
  </div>;
}
