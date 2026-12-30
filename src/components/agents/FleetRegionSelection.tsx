import { useId, useLayoutEffect, useRef, useState, type PointerEvent } from "react";
import { useT } from "../../lib/i18n";
import type { RegionRect } from "../../lib/orchestration/localOcr";
import { validRegion, type Display, type ScreenReview } from "../../lib/orchestration/localRegion";
import { Button } from "../ui/Button";

interface Props {
  info: ScreenReview;
  disabled: boolean;
  select: (target: Display, region: RegionRect, label: string) => void;
}
const dimensions = ["x", "y", "width", "height"] as const;
type Field = typeof dimensions[number];
const blank = { x: "", y: "", width: "", height: "" };
const number = (text: string) => /^(0|[1-9]\d{0,4})$/.test(text) ? Number(text) : NaN;

function point(target: HTMLDivElement, event: PointerEvent, monitor: Display) {
  const bounds = target.getBoundingClientRect();
  if (!bounds.width || !bounds.height) return;
  const pos = (v: number, length: number) => Math.max(0, Math.min(length, Math.round(v * length / monitor.step) * monitor.step));
  return {
    x: pos((event.clientX - bounds.left) / bounds.width, monitor.width),
    y: pos((event.clientY - bounds.top) / bounds.height, monitor.height),
  };
}

function Diagram({ display, area, change, disabled }: {
  display: Display;
  area?: RegionRect;
  change: (region?: RegionRect) => void;
  disabled: boolean;
}) {
  const origin = useRef<{ x: number; y: number; pointer: number } | undefined>(undefined);
  function draw(event: PointerEvent<HTMLDivElement>) {
    const start = origin.current;
    if (disabled || !start || event.pointerId !== start.pointer) return;
    const end = point(event.currentTarget, event, display);
    if (!end) return change();
    change({
      x: Math.min(start.x, end.x), y: Math.min(start.y, end.y),
      width: Math.abs(start.x - end.x), height: Math.abs(start.y - end.y),
    });
  }
  return <div aria-hidden="true" data-testid="fleet-region-diagram"
    className="relative max-w-full touch-none select-none overflow-hidden bg-[var(--taomni-bg)] outline outline-1 outline-[var(--taomni-card-border)]"
    style={{ aspectRatio: display.width / display.height, width: Math.min(420, 180 * display.width / display.height),
      cursor: disabled ? "default" : "crosshair" }}
    onPointerDown={(event) => {
      if (disabled || event.button !== 0 || !event.isPrimary || origin.current) return;
      const start = point(event.currentTarget, event, display);
      if (!start) return;
      event.currentTarget.setPointerCapture(event.pointerId);
      origin.current = { ...start, pointer: event.pointerId };
      change();
    }}
    onPointerMove={draw}
    onPointerUp={(event) => {
      if (origin.current?.pointer !== event.pointerId) return;
      draw(event);
      origin.current = undefined;
    }}
    onLostPointerCapture={(event) => {
      if (origin.current?.pointer === event.pointerId) {
        origin.current = undefined;
        change();
      }
    }}>
    {area && <div className="absolute border-2 border-dashed border-[var(--taomni-text)]"
      style={{ left: area.x / display.width * 100 + "%", top: area.y / display.height * 100 + "%",
        width: area.width / display.width * 100 + "%", height: area.height / display.height * 100 + "%" }} />}
  </div>;
}

export function FleetRegionSelection({ info, disabled, select }: Props) {
  const t = useT();
  const hint = useId();
  const picker = useRef<HTMLSelectElement>(null);
  const consent = useRef<HTMLInputElement>(null);
  const [target, setTarget] = useState("");
  const [values, setValues] = useState(blank);
  const [approved, setApproved] = useState(false);
  const [adjusted, setAdjusted] = useState(false);
  const display = info.displays.find((d) => d.display === target);
  const region: RegionRect = {
    x: number(values.x), y: number(values.y), width: number(values.width), height: number(values.height),
  };
  const valid = !!display && validRegion(display, region);
  const label = (d: Display) => t("orchestration.regionDisplay", {
    index: info.displays.indexOf(d) + 1, width: d.width, height: d.height, left: d.left, top: d.top,
  }) + (d.primary ? t("orchestration.regionPrimary") : "");
  useLayoutEffect(() => { picker.current?.focus(); }, []);

  function change(next: typeof values, clamped = false) {
    setApproved(false);
    setAdjusted(clamped);
    setValues(next);
  }
  function update(area?: RegionRect) {
    change(area ? { x: String(area.x), y: String(area.y), width: String(area.width), height: String(area.height) } : blank);
  }
  function review() {
    if (!disabled && approved && valid && display) select(display, region, label(display));
  }

  const limits = (key: Field) => {
    if (!display) return [0, 0];
    if (key === "x") return [0, display.width - display.step];
    if (key === "y") return [0, display.height - display.step];
    return [display.step, Math.min(2048, display[key])];
  };
  return <fieldset disabled={disabled} className="min-w-0 space-y-2">
    <legend className="font-medium">{t("orchestration.regionSelect")}</legend>
    <label className="block">
      {t("orchestration.regionMonitor")}
      <select ref={picker} className="taomni-input w-full" data-testid="fleet-region-monitor" value={target}
        onChange={(event) => { setTarget(event.target.value); change(blank); }}>
        <option value="">{t("orchestration.regionPlaceholder")}</option>
        {info.displays.map((d) => <option key={d.display} value={d.display}>{label(d)}</option>)}
      </select>
    </label>
    {display && <>
      <p id={hint} className="text-[var(--taomni-text-muted)]">{t("orchestration.regionGeometry", { step: display.step })}</p>
      <Diagram key={target} display={display} area={valid ? region : undefined} change={update} disabled={disabled} />
      <div className="grid grid-cols-2 gap-2">
        {dimensions.map((key) => {
          const [min, max] = limits(key);
          return <label key={key}>
            {t(`orchestration.regionField${key}`)}
            <input type="number" min={min} max={max} step={display.step} inputMode="numeric" autoComplete="off"
              aria-describedby={hint} className="taomni-input w-full" data-testid={`fleet-region-${key}`}
              value={values[key]} aria-invalid={!!values[key] && !(region[key] >= min && region[key] <= max && region[key] % display.step === 0)}
              onChange={(event) => change({ ...values, [key]: event.target.value })}
              onBlur={(event) => {
                const n = event.target.valueAsNumber;
                if (!Number.isFinite(n)) return;
                const value = String(Math.min(max, Math.max(min, Math.trunc(n / display.step) * display.step)));
                if (value !== values[key]) change({ ...values, [key]: value }, true);
              }}
              onKeyDown={(event) => {
                if (event.nativeEvent.isComposing || event.keyCode === 229) { event.stopPropagation(); return; }
                if (event.key !== "Enter") return;
                event.preventDefault();
                event.stopPropagation();
                if (valid && !event.repeat) {
                  if (approved) review();
                  else consent.current?.focus();
                }
              }} />
          </label>;
        })}
      </div>
      {adjusted && <p role="status" data-testid="fleet-region-adjusted">{t("orchestration.regionAdjusted")}</p>}
      {!valid && Object.values(values).every(Boolean) &&
        <p role="alert" data-testid="fleet-region-bounds">{t("orchestration.regionBounds")}</p>}
      <label className="flex items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" ref={consent} disabled={!valid} checked={valid && approved}
          data-testid="fleet-region-agree" onChange={(event) => setApproved(event.target.checked)} />
        {t("orchestration.regionAgree")}
      </label>
      <Button variant="danger" data-testid="fleet-region-review" disabled={disabled || !valid || !approved} onClick={review}>
        {t("orchestration.regionReview")}
      </Button>
    </>}
  </fieldset>;
}
