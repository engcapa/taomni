import { workbookSelectionStats } from "./workbookBand.js";
import { columnName } from "./workbook.js";

const { React } = globalThis.__taomniHost;

export function WorkbookSelectionStatus({ session, sheetId, revision, cells, kind, start, end, label }) {
  const first = kind && start[kind];
  const last = kind && end[kind];
  const request = React.useMemo(() => kind ? { revision, sheetId, kind, first, last } : null,
    [revision, sheetId, kind, first, last]);
  const [result, setResult] = React.useState(null);
  React.useEffect(() => {
    if (!request) return;
    let current = true;
    session.call("bandStats", request).then(
      (stats) => { if (current) setResult({ request, stats }); },
      () => { if (current) setResult({ request, unavailable: true }); },
    );
    return () => { current = false; };
  }, [session, request]);

  const cellAddress = (point) => columnName(point.column) + (point.row + 1);
  const from = cellAddress(start);
  const to = cellAddress(end);
  const bandLabel = kind === "row" ? `${first + 1}:${last + 1}` : kind && `${columnName(first)}:${columnName(last)}`;
  const address = bandLabel || (from === to ? from : from + ":" + to);
  const stats = kind ? result?.request === request && result.stats : workbookSelectionStats(cells.filter((cell) =>
    cell.row >= start.row && cell.row <= end.row && cell.column >= start.column && cell.column <= end.column));
  const format = (value) => value.toLocaleString(label("zh-CN", "en-US"), { maximumSignificantDigits: 12 });

  return <div className="taoffice-excel-selection-status" role="status" aria-live="polite" aria-busy={Boolean(request && result?.request !== request)} data-testid="taoffice-excel-selection-status">
    <span>{label("选区", "Selection")} {address}</span>
    {stats && <>
      {stats.numbers > 0 && <span>{label("平均值", "Average")} {format(stats.sum / stats.numbers)}</span>}
      <span>{label("计数", "Count")} {format(stats.count)}</span>
      {stats.numbers > 0 && <span>{label("求和", "Sum")} {format(stats.sum)}</span>}
    </>}
    {request && result?.request === request && result.unavailable && <span>{label("选区统计不可用", "Selection statistics unavailable")}</span>}
  </div>;
}
