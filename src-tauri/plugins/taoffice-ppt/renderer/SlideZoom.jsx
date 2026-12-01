import { Maximize, Minus, Plus } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";
import { clampSlideZoom, MAX_SLIDE_ZOOM, MIN_SLIDE_ZOOM, SLIDE_ZOOM_STEP, stepSlideZoom } from "./slideZoom.js";

const { React } = globalThis.__taomniHost;

export function SlideZoom({ zoom, fitted, onChange, label }) {
  const [input, setInput] = React.useState(null);
  const [clamped, setClamped] = React.useState(false);
  const shownZoom = Math.round(zoom * 100) / 100;
  const fitName = label("适应窗口", "Fit slide to window");
  const minusName = label("缩小幻灯片", "Zoom out slide");
  const plusName = label("放大幻灯片", "Zoom in slide");
  const inputName = label("幻灯片缩放百分比", "Slide zoom percentage");
  const sliderName = label("幻灯片缩放", "Slide zoom");
  const limit = React.useId();
  const bounded = zoom <= MIN_SLIDE_ZOOM || zoom >= MAX_SLIDE_ZOOM;
  const iconClass = "taomni-btn taoffice-ppt-zoom-button";

  function change(percent) {
    setInput(null);
    setClamped(false);
    onChange(percent);
  }

  function commit() {
    if (input && Number.isFinite(Number(input))) {
      const percent = Number(input);
      const next = clampSlideZoom(percent);
      setClamped(percent < MIN_SLIDE_ZOOM || percent > MAX_SLIDE_ZOOM);
      onChange(next);
    }
    setInput(null);
  }

  return <div className="taoffice-ppt-zoom" role="group" aria-label={sliderName}>
    <IconButton className={iconClass} data-variant="ghost" data-testid="taoffice-ppt-zoom-out" label={minusName}
      disabled={zoom <= MIN_SLIDE_ZOOM} hint={zoom <= MIN_SLIDE_ZOOM ? minusName + " (10%)" : undefined}
      onClick={() => change(stepSlideZoom(zoom, -1))}><Minus size={14} aria-hidden="true" /></IconButton>
    <input type="range" className="taoffice-ppt-zoom-slider" data-testid="taoffice-ppt-zoom-slider" aria-label={sliderName}
      min={MIN_SLIDE_ZOOM} max={MAX_SLIDE_ZOOM} step={1} value={clampSlideZoom(zoom)} aria-valuetext={clampSlideZoom(zoom) + "%"}
      onChange={(event) => change(Number(event.currentTarget.value))}
      onKeyDown={(event) => {
        if (event.ctrlKey || event.altKey || event.metaKey || event.nativeEvent.isComposing || event.keyCode === 229) return;
        const direction = { ArrowLeft: -1, ArrowDown: -1, ArrowRight: 1, ArrowUp: 1 }[event.key];
        const boundary = { Home: MIN_SLIDE_ZOOM, End: MAX_SLIDE_ZOOM }[event.key];
        if (!direction && !boundary) return;
        event.preventDefault();
        change(boundary ?? clampSlideZoom(clampSlideZoom(zoom) + direction * (event.shiftKey ? SLIDE_ZOOM_STEP : 1)));
      }} />
    <IconButton className={iconClass} data-variant="ghost" data-testid="taoffice-ppt-zoom-in" label={plusName}
      disabled={zoom >= MAX_SLIDE_ZOOM} hint={zoom >= MAX_SLIDE_ZOOM ? plusName + " (400%)" : undefined}
      onClick={() => change(stepSlideZoom(zoom, 1))}><Plus size={14} aria-hidden="true" /></IconButton>
    <label className="taoffice-ppt-zoom-value">
      <input type="number" className="taomni-input" inputMode="numeric" aria-label={inputName}
        data-testid="taoffice-ppt-zoom-value" min={MIN_SLIDE_ZOOM} max={MAX_SLIDE_ZOOM} step={1}
        aria-describedby={bounded || clamped ? limit : undefined} value={input ?? shownZoom}
        onChange={(event) => { setInput(event.currentTarget.value); setClamped(false); }} onBlur={commit}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.keyCode === 229) return;
          if (event.key === "Enter") {
            event.preventDefault();
            commit();
          } else if (event.key === "Escape" && input !== null) {
            event.preventDefault();
            event.stopPropagation();
            setInput(null);
          }
        }} />
      <span aria-hidden="true">%</span>
    </label>
    <IconButton className={iconClass} data-variant="ghost" data-testid="taoffice-ppt-zoom-fit" label={fitName}
      aria-pressed={fitted} onClick={() => change(null)}><Maximize size={14} aria-hidden="true" /></IconButton>
    <span id={limit} data-testid="taoffice-ppt-zoom-limit" role={clamped ? "status" : undefined} hidden={!clamped}
      className="taoffice-ppt-zoom-limit">
      {label("缩放范围 10%–400%。", "Zoom range 10%–400%.")}
    </span>
  </div>;
}
