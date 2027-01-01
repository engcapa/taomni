import { useId, useMemo, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { noLinks, type FeedRegistry, type LinkFilter } from "../../lib/orchestration/feedLinks";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { ThemedSelect } from "../ThemedSelect";
import { Button } from "../ui/Button";
import { chooseLink, useFeedView } from "./feedView";

type PickerProps = {
  index: FeedRegistry;
  field: keyof LinkFilter;
  values: string[];
  selected: string;
  disabled: boolean;
};

const pageSize = 100;

function Picker({ index, field, values, selected, disabled }: PickerProps) {
  const t = useT();
  const name = t(field === "worktree" ? "orchestration.feedWorktree" : "orchestration.feedPR");
  const selector = field === "worktree" ? "fleet-feed-worktree" : "fleet-feed-pr";
  const [start, setStart] = useState(() => Math.max(0, Math.floor(values.indexOf(selected) / pageSize)) * pageSize);
  const options = useMemo(() => {
    const visible = values.slice(start, start + pageSize);
    if (selected && !visible.includes(selected)) visible.unshift(selected);
    return [
      { value: "", label: t(values.length ? "orchestration.feedLinkAll" : "orchestration.feedNoKeys") },
      ...visible.map((id) => ({ label: id, value: id })),
    ];
  }, [values, selected, start, t]);
  const change = (id: string) => chooseLink(index, field, id);
  const ranges = Array.from({ length: Math.ceil(values.length / pageSize) }, (_, page) => ({
    value: String(page * pageSize),
    label: `${page * pageSize + 1}–${Math.min(values.length, (page + 1) * pageSize)} / ${values.length}`,
  }));
  function page(value: string) {
    if (!ranges.some((range) => range.value === value) || disabled) return;
    change("");
    setStart(Number(value));
  }
  // Page the shared combobox so opening it never mounts thousands of options.
  return <div className="min-w-0 space-y-1">
    {ranges.length > 1 && (ranges.length <= 12 ? <label className="block space-y-1">
      <span>{t("orchestration.feedLinkRange", { name })}</span>
      <select className="taomni-input w-full" data-testid={selector + "-range"} disabled={disabled}
        value={String(start)} onChange={(e) => page(e.target.value)}>
        {ranges.map((range) => <option key={range.value} value={range.value}>{range.label}</option>)}
      </select>
    </label> : <ThemedSelect label={t("orchestration.feedLinkRange", { name })}
      className="w-full" disabled={disabled} value={String(start)} onChange={page}
      testId={selector + "-range"} options={ranges} />)}
    {options.length <= 12 ? <label className="block space-y-1">
      <span>{name}</span>
      <select className="taomni-input w-full min-w-0" data-testid={selector} value={selected}
        disabled={disabled || !values.length} onChange={(e) => change(e.target.value)}>
        {options.map((row) => <option key={row.value} value={row.value}>{row.label}</option>)}
      </select>
    </label> : <>
      <span>{name}</span>
      <ThemedSelect label={name} testId={selector} options={options} value={selected} disabled={disabled}
        onChange={change} className="w-full" />
    </>}
    {selected && <bdi className="block break-all font-mono text-ui-small">{selected}</bdi>}
  </div>;
}

export function FleetFeedLinks({ index }: { index: FeedRegistry }) {
  const t = useT();
  const panel = useId();
  const opener = useRef<HTMLButtonElement>(null);
  const loading = useOrchestrationStore((state) => state.loading);
  const selected = useFeedView((state) => state.links);
  const open = useFeedView((state) => state.linksOpen);
  const changed = useFeedView((state) => state.linksChanged);
  const worktrees = useMemo(() => [...index.worktrees.keys()].sort(), [index]);
  const requests = useMemo(() => [...index.pullRequests.keys()].sort(), [index]);
  const count = Number(!!selected.worktree) + Number(!!selected.pullRequest);

  return <div className="min-w-0 space-y-2 text-xs">
    <div className="flex flex-wrap items-center gap-1">
      <Button ref={opener} data-testid="fleet-feed-links-toggle" aria-expanded={open}
        aria-controls={open ? panel : undefined} onClick={() => useFeedView.setState({ linksOpen: !open })}>
        {count ? t("orchestration.feedLinkActive", { count }) : t("orchestration.feedLinkFilters")}
      </Button>
      {count > 0 && <Button data-testid="fleet-feed-links-clear" aria-label={t("orchestration.feedLinkClearHint")}
        onClick={() => {
          useFeedView.setState({ links: noLinks, linksChanged: false });
          opener.current?.focus();
        }}>{t("orchestration.feedLinkClear")}</Button>}
    </div>
    {changed && <p role="status">{t("orchestration.feedLinkChanged")}</p>}
    {open && <div id={panel} className="space-y-2" aria-busy={loading}>
      <p className="text-[var(--taomni-text-muted)]">{t("orchestration.feedLinkHelp")}</p>
      <Picker key={"wt" + JSON.stringify(worktrees)} index={index} field="worktree"
        selected={selected.worktree} values={worktrees} disabled={loading} />
      <Picker key={"pr" + JSON.stringify(requests)} index={index} field="pullRequest"
        selected={selected.pullRequest} values={requests} disabled={loading} />
      {(index.moreWorktrees || index.morePullRequests) &&
        <div data-testid="fleet-feed-links-more" role="status" className="text-[var(--taomni-text-muted)]">
          {index.moreWorktrees && <p>{t("orchestration.feedMoreTrees")}</p>}
          {index.morePullRequests && <p>{t("orchestration.feedMorePRs")}</p>}
        </div>}
    </div>}
  </div>;
}
