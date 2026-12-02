const { React } = globalThis.__taomniHost;

function Picture({ picture, frame }) {
  const [url, setUrl] = React.useState(null);
  React.useEffect(() => {
    const source = URL.createObjectURL(picture.blob);
    setUrl(source);
    return () => URL.revokeObjectURL(source);
  }, [picture.blob]);
  const { crop } = picture;
  return frame && url && <div className="taoffice-excel-picture" style={frame}>
    <img alt={picture.alt} src={url} draggable={false} style={{
      left: -100 * crop.x / crop.w + "%", top: -100 * crop.y / crop.h + "%",
      width: 100 / crop.w + "%", height: 100 / crop.h + "%",
    }} />
  </div>;
}

export function WorksheetPictures({ pictures }) {
  const layer = React.useRef(null);
  const [frames, setFrames] = React.useState([]);
  React.useLayoutEffect(() => {
    const table = layer.current.parentElement.querySelector("table");
    function measure() {
      const origin = layer.current.getBoundingClientRect();
      const columns = [...table.tHead.rows[0].cells].slice(1);
      const rows = [...table.tBodies[0].rows];
      const columnBounds = new Map(columns.map((cell) => [Number(cell.getAttribute("aria-colindex")) - 2, cell.getBoundingClientRect()]));
      const rowBounds = new Map(rows.map((row) => [Number(row.getAttribute("aria-rowindex")) - 2, row.getBoundingClientRect()]));
      function position({ row, column }) {
        const x = columnBounds.get(column.index);
        const y = rowBounds.get(row.index);
        return x && y && { x: x.left - origin.left + column.fraction * x.width,
          y: y.top - origin.top + row.fraction * y.height };
      }
      setFrames(pictures.map(({ from, to }) => {
        const start = position(from);
        const end = position(to);
        return start && end && { left: start.x, top: start.y, width: end.x - start.x, height: end.y - start.y };
      }));
    }
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(table);
    return () => observer.disconnect();
  }, [pictures]);
  return <div ref={layer} className="taoffice-excel-chart-layer">
    {pictures.map((picture, index) => <Picture key={index} picture={picture} frame={frames[index]} />)}
  </div>;
}
