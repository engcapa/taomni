import { useT } from "../../lib/i18n";
import type { UsageRange } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";

interface Props {
  range: UsageRange;
  disabled: boolean;
  onChoose: (next: UsageRange) => void;
}

export function FleetUsageRange({ range, disabled, onChoose }: Props) {
  const t = useT();
  const choices: { id: UsageRange; label: string }[] = [
    { id: "7d", label: t("orchestration.usageRange7d") },
    { id: "30d", label: t("orchestration.usageRange30d") },
    { id: "92d", label: t("orchestration.usageRange92d") },
    { id: "all", label: t("orchestration.usageRangeAll") },
  ];

  return <div role="radiogroup" aria-label={t("orchestration.usagePeriod")}
    className="inline-flex rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] p-0.5 text-ui-small">
    {choices.map(({ id, label }, index) => (
      <Button key={id} variant="ghost" role="radio" data-testid={`usage-range-${id}`}
        aria-checked={range === id} tabIndex={range === id ? 0 : -1} disabled={disabled}
        onClick={() => onChoose(id)}
        onKeyDown={(event) => {
          if (disabled || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229
            || event.metaKey || event.altKey || event.ctrlKey || event.shiftKey) return;
          let next: number;
          switch (event.key) {
            case "ArrowDown":
            case "ArrowRight": next = (index + 1) % choices.length; break;
            case "ArrowUp":
            case "ArrowLeft": next = (index + choices.length - 1) % choices.length; break;
            case "Home": next = 0; break;
            case "End": next = choices.length - 1; break;
            default: return;
          }
          event.preventDefault();
          event.stopPropagation();
          event.currentTarget.parentElement?.querySelectorAll<HTMLButtonElement>('[role="radio"]')[next]?.focus();
          onChoose(choices[next].id);
        }}
        className="px-2 py-0.5 text-ui-small"
        style={range === id ? { background: "var(--taomni-selected)", color: "var(--taomni-text)", fontWeight: 600 } : undefined}>
        {label}
      </Button>
    ))}
  </div>;
}
