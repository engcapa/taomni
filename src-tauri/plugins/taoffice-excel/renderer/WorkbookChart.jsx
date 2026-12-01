import { columnName } from "./workbook.js";

const { React } = globalThis.__taomniHost;
const colors = ["#4472c4", "#ed7d31", "#70ad47", "#8064a2", "#329aac", "#c0547a", "#997847"];

function locate(layer, { start, end }) {
  const grid = layer.parentElement;
  const cell = ({ row, column }) => grid.querySelector('[data-address="' + columnName(column) + (row + 1) + '"]');
  const first = cell(start);
  if (!first) return null;
  const last = cell(end);
  const origin = layer.getBoundingClientRect();
  const from = first.getBoundingClientRect();
  const to = last?.getBoundingClientRect();
  const top = from.top - origin.top;
  const left = from.left - origin.left;
  return { top, left, width: to ? Math.max(180, to.left - from.left) : 340,
    height: to ? Math.max(160, to.top - from.top) : 260 };
}

export function WorkbookChartLayer({ charts, label }) {
  const ref = React.useRef(null);
  const [frames, setFrames] = React.useState([]);
  React.useLayoutEffect(() => {
    const layer = ref.current;
    const update = () => setFrames(charts.map(({ frame }) => locate(layer, frame)));
    update();
    const observer = new ResizeObserver(update);
    const table = layer.parentElement.querySelector("table");
    if (table) observer.observe(table);
    return () => observer.disconnect();
  }, [charts]);
  return <div className="taoffice-excel-chart-layer" ref={ref}>
    {charts.map((chart, index) => frames[index] && <WorkbookChart key={chart.id} chart={chart}
      frame={frames[index]} label={label} />)}
  </div>;
}

function WorkbookChart({ chart, frame, label }) {
  const { categories, series } = chart;
  const data = series.flatMap(({ values }) => values.filter((value) => value !== null));
  const min = Math.min(0, ...data);
  const max = Math.max(0, ...data);
  const extent = max - min || 1;
  const zero = -min * 100 / extent;
  const title = label("柱形图", "Column chart");

  return <figure className="taoffice-excel-chart" style={frame} data-testid="taoffice-excel-chart"
    aria-label={title} data-source={chart.categoryRef}>
    <div className="taoffice-excel-chart-plot" aria-hidden="true">
      <div className="taoffice-excel-chart-zero" style={{ bottom: zero + "%" }} />
      {categories.map((category, index) => <div className="taoffice-excel-chart-category" key={index}>
        <div className="taoffice-excel-chart-columns">
          {series.map(({ values }, seriesIndex) => {
            const value = values[index];
            const style = { backgroundColor: colors[seriesIndex],
              bottom: (value < 0 ? zero + value * 100 / extent : zero) + "%",
              height: Math.abs(value) * 100 / extent + "%" };
            return <div key={seriesIndex} className="taoffice-excel-chart-bar-track">
              {value !== null && <span className="taoffice-excel-chart-bar" style={style} />}
            </div>;
          })}
        </div>
        <span className="taoffice-excel-chart-category-name">{category}</span>
      </div>)}
    </div>
    <figcaption className="taoffice-excel-chart-legend">
      {series.map(({ title }, index) => <span key={index}>
        <i style={{ backgroundColor: colors[index] }} aria-hidden="true" />{title}
      </span>)}
    </figcaption>
    <table className="taoffice-excel-chart-data" data-testid="taoffice-excel-chart-data">
      <thead><tr><th scope="col">{label("类别", "Category")}</th>
        {series.map(({ title }, index) => <th scope="col" key={index}>{title}</th>)}</tr></thead>
      <tbody>{categories.map((category, index) => <tr key={index}>
        <th scope="row">{category}</th>
        {series.map(({ values }, seriesIndex) => <td key={seriesIndex}>{values[index]}</td>)}
      </tr>)}</tbody>
    </table>
  </figure>;
}
