import { Spline } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";
import { readSlideConnectors, slideConnectorKey } from "./presentationConnections.js";

const { React } = globalThis.__taomniHost;
const empty = [];
const sameConnection = ({ start, end }, first, second) =>
  (start === first && end === second) || (start === second && end === first);

export function useSlideConnectors({ presentation, path, boxes, draft, active, editable, label }) {
  const [choice, setChoice] = React.useState(null);
  const base = React.useMemo(() => readSlideConnectors(presentation.parts, path), [presentation, path]);
  const key = slideConnectorKey(path);
  const added = draft.edits.get(key) ?? empty;
  const candidates = boxes.filter((box) => box.connectable);
  const connections = [...base, ...added];
  const valid = editable && active && candidates.length > 1;
  const choosing = valid && choice?.path === path;

  React.useLayoutEffect(() => {
    if (!choosing && choice) setChoice(null);
  }, [choosing, choice]);

  function toggle(event) {
    if (choosing) cancel();
    else if (valid) setChoice({ path, trigger: event.currentTarget, start: null });
  }

  function cancel() {
    setChoice(null);
    if (choice?.trigger?.getClientRects().length) choice.trigger.focus({ preventScroll: true });
  }

  function pick(id) {
    if (!choosing || id === choice.start || !candidates.some((box) => box.id === id)) return;
    if (choice.start === null) {
      setChoice({ ...choice, start: id });
      return;
    }
    if (connections.some((connection) => sameConnection(connection, choice.start, id))) {
      setChoice({ ...choice, duplicate: true });
      return;
    }
    draft.edit(key, [...added, { start: choice.start, end: id }], empty);
    cancel();
  }

  const reason = !editable ? label("返回可编辑的幻灯片画布以添加连接器。", "Return to an editable slide canvas to add a connector.")
    : candidates.length < 2 ? label("当前幻灯片需要两个可连接的形状。", "This slide needs two connectable shapes.") : "";
  const message = !choosing ? "" : choice.duplicate
    ? label("这两个形状已连接。请选择另一终点。", "These shapes are already connected. Choose another endpoint.")
    : choice.start === null ? label("选择连接器的起点形状。", "Select the first shape for the connector.")
      : label("选择连接器的终点形状。", "Select the second shape for the connector.");

  return { connections, choosing: choosing ? { start: choice.start, pick, cancel } : null,
    control: { pressed: choosing, enabled: valid, reason, message, toggle } };
}

export function SlideConnectorControl({ control, label }) {
  const explanation = React.useId();
  const text = label("添加连接器", "Add connector");
  return <>
    <IconButton className="taoffice-ribbon-icon" data-testid="taoffice-ppt-connect-shapes" label={text}
      disabled={!control.enabled} aria-pressed={Boolean(control.pressed)}
      aria-describedby={control.reason || control.message ? explanation : undefined} onClick={control.toggle}>
      <Spline size={17} aria-hidden="true" />
    </IconButton>
    {(control.message || control.reason) && <span data-testid="taoffice-ppt-connector-status" id={explanation}
      className="taoffice-ppt-structure-status" role="status">{control.message || control.reason}</span>}
  </>;
}
