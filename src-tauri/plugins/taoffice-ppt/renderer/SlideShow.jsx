import { ChevronLeft, ChevronRight, Play } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { ModalSurface } from "../../../crates/taomni-plugin-api/frontend/ui/ModalSurface.tsx";
import { readSlideAnimations, slideAnimationKey } from "./presentationAnimations.js";
import { presentationPreviewBytes } from "./presentationPackage.js";
import { slideTransitionKey } from "./presentationTransitions.js";
import { SlidePreview } from "./SlidePreview.jsx";

const { React } = globalThis.__taomniHost;

export function SlideShowCommands({ canStart, platform, onStart, label }) {
  return <div className="taoffice-ppt-transition-controls">
    {[false, true].map((current) => {
      const text = current ? label("从当前幻灯片开始", "From current slide") : label("从头开始", "From beginning");
      const shortcut = current ? (platform === "macos" ? "⇧F5" : "Shift+F5") : "F5";
      return <Button key={String(current)} disabled={!canStart}
        data-testid={current ? "taoffice-ppt-show-current" : "taoffice-ppt-show-first"}
        data-taomni-tooltip={text + " (" + shortcut + ")"}
        onClick={(event) => onStart(current, event.currentTarget)}><Play size={14} aria-hidden="true" />{text}</Button>;
    })}
  </div>;
}

function captureImage(image, canvas) {
  canvas.width = image.naturalWidth;
  canvas.height = image.naturalHeight;
  canvas.getContext("2d").drawImage(image, 0, 0);
}

function revealObject(previous, next, overlay, entry) {
  const width = next.width;
  const height = next.height;
  const before = previous.getContext("2d").getImageData(0, 0, width, height);
  const revealed = next.getContext("2d").getImageData(0, 0, width, height);
  const pixels = revealed.data;
  let left = width, right = 0, top = height, bottom = 0;
  for (let offset = 0; offset < pixels.length; offset += 4) {
    if (before.data[offset] === pixels[offset] && before.data[offset + 1] === pixels[offset + 1]
      && before.data[offset + 2] === pixels[offset + 2] && before.data[offset + 3] === pixels[offset + 3]) {
      pixels[offset + 3] = 0;
    } else {
      const pixel = offset / 4;
      const x = pixel % width;
      const y = Math.floor(pixel / width);
      left = Math.min(left, x);
      right = Math.max(right, x);
      top = Math.min(top, y);
      bottom = Math.max(bottom, y);
    }
  }
  if (left > right) return null;
  overlay.width = width;
  overlay.height = height;
  overlay.getContext("2d").putImageData(revealed, 0, 0);
  const start = entry.effect === "fade" ? { opacity: 0 }
    : entry.effect === "fly" ? { transform: "translateY(" + (100 - top * 100 / height) + "%)" }
      : { transform: "scale(.667)", transformOrigin: ((left + right) * 50 / width) + "% " + ((top + bottom) * 50 / height) + "%" };
  return overlay.animate([start, { opacity: 1, transform: "none", transformOrigin: start.transformOrigin }],
    { duration: entry.duration, easing: "ease-out" });
}

export function SlideShow({ opening, presentation, slides, hiddenSlides, titles, edits, close, label }) {
  const id = React.useId();
  const sequence = React.useMemo(() => slides.flatMap((slide, index) => {
    if (opening.preview ? slide.path !== opening.path : hiddenSlides[index]) return [];
    const timing = readSlideAnimations(slide.xml);
    const entries = opening.preview ? [opening.preview] : edits.get(slideAnimationKey(slide.path)) ?? timing.entries;
    return [{ index, slide, entries, advanced: !timing.editable, title: titles[index] }];
  }), [opening, slides, hiddenSlides, titles, edits]);
  const first = Math.max(0, sequence.findIndex(({ slide }) => slide.path === opening.path));
  const [scene, setScene] = React.useState({ index: first, revealed: 0 });
  const [painted, setPainted] = React.useState(null);
  const [previewStarted, setPreviewStarted] = React.useState(false);
  const frame = React.useRef(null);
  const stage = React.useRef(null);
  const overlay = React.useRef(null);
  const motion = React.useRef(null);
  const page = sequence[scene.index];
  const ready = painted === scene;
  const bytes = React.useMemo(() => {
    const hidden = new Set(page.entries.slice(scene.revealed).map(({ shape }) => shape));
    return presentationPreviewBytes(presentation, edits, { path: page.slide.path, hidden });
  }, [presentation, edits, page, scene]);
  const effect = edits.get(slideTransitionKey(page.slide.path)) ?? page.slide.transition;
  const transition = React.useMemo(() => !opening.preview && (effect === "fade" || effect === "push") ? { effect } : null,
    [opening.preview, effect, page]);
  const title = opening.preview ? label("预览动画", "Preview animation") : label("幻灯片放映", "Slide show");
  const description = label("第 " + (scene.index + 1) + " 张，共 " + sequence.length + " 张",
    "Slide " + (scene.index + 1) + " of " + sequence.length);

  React.useEffect(() => () => motion.current?.cancel(), []);

  function paint(image) {
    motion.current?.cancel();
    const next = document.createElement("canvas");
    captureImage(image, next);
    const previous = frame.current;
    const nextEffect = previous?.index === scene.index && scene.revealed === previous.revealed + 1
      ? page.entries[scene.revealed - 1] : null;
    const canvas = stage.current;
    const layer = overlay.current;
    const finish = () => {
      canvas.width = next.width;
      canvas.height = next.height;
      canvas.getContext("2d").drawImage(next, 0, 0);
      layer.hidden = true;
      setPainted(scene);
    };
    frame.current = { ...scene, pixels: next };
    if (nextEffect && nextEffect.effect !== "appear" && previous.pixels.width === next.width && previous.pixels.height === next.height
      && !window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      motion.current = revealObject(previous.pixels, next, layer, nextEffect);
      if (motion.current) {
        layer.hidden = false;
        motion.current.onfinish = finish;
      } else finish();
    } else {
      finish();
      if (transition && previous?.index !== scene.index && !window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
        const keyframes = transition.effect === "push" ? [{ transform: "translateX(100%)" }, { transform: "none" }]
          : [{ opacity: 0 }, { opacity: 1 }];
        motion.current = canvas.animate(keyframes, { duration: 350, easing: "ease-out" });
      }
    }
    if (opening.preview && !previewStarted) {
      setPreviewStarted(true);
      setScene({ index: scene.index, revealed: 1 });
    }
  }

  function advance() {
    if (!ready || opening.preview) return;
    if (scene.revealed < page.entries.length) {
      setScene({ index: scene.index, revealed: scene.revealed + 1 });
    } else if (scene.index < sequence.length - 1) {
      setScene({ index: scene.index + 1, revealed: 0 });
    } else close();
  }

  function back() {
    if (!ready || opening.preview) return;
    if (scene.revealed) {
      setScene({ index: scene.index, revealed: scene.revealed - 1 });
    } else if (scene.index) {
      setScene({ index: scene.index - 1, revealed: sequence[scene.index - 1].entries.length });
    }
  }

  return <ModalSurface className="taoffice-ppt-show" data-testid="taoffice-ppt-show"
    aria-labelledby={id + "-title"} aria-describedby={id + "-position"}
    initialFocus='[data-testid="taoffice-ppt-show-close"]' returnFocus={opening.trigger} onCancel={close}
    onKeyDown={(event) => {
      if (opening.preview || event.isComposing || event.nativeEvent.isComposing || event.keyCode === 229
        || event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
      const backwards = ["ArrowLeft", "ArrowUp", "PageUp"].includes(event.key);
      const forwards = ["ArrowRight", "ArrowDown", "PageDown"].includes(event.key);
      if (!backwards && !forwards && !["Home", "End"].includes(event.key)) return;
      event.preventDefault();
      if (backwards) back();
      else if (forwards) advance();
      else if (ready) {
        const index = event.key === "Home" ? 0 : sequence.length - 1;
        setScene({ index, revealed: 0 });
      }
    }}>
    <header><h2 id={id + "-title"}>{title}</h2>
      <Button variant="ghost" data-testid="taoffice-ppt-show-close" onClick={close}>{opening.preview
        ? label("关闭预览", "Close preview") : label("结束放映", "End show")}</Button>
    </header>
    <div className="taoffice-ppt-show-body">
      <SlidePreview bytes={bytes} slide={page.index} width={presentation.width} height={presentation.height}
        description={page.title || description} label={label} onImageReady={paint}>
        {(image) => <div className="taoffice-ppt-show-scene" data-testid="taoffice-ppt-show-scene"
          data-slide={page.index + 1} data-step={ready ? scene.revealed : undefined}
          data-revealed={ready ? page.entries.slice(0, scene.revealed).map(({ shape }) => shape).join(" ") : undefined}
          style={{ "--taoffice-slide-ratio": presentation.width / presentation.height }}>
          <div className="taoffice-ppt-show-source">{image}</div>
          <div className="taoffice-ppt-show-stage" data-painted={Boolean(painted)}>
            <canvas ref={stage} data-testid="taoffice-ppt-show-image" role="img" aria-label={page.title || description} />
            <canvas ref={overlay} aria-hidden="true" hidden />
          </div>
        </div>}
      </SlidePreview>
      {page.advanced && <p role="status">{label("高级动画可在 PowerPoint 中放映。", "Advanced animations play in PowerPoint.")}</p>}
    </div>
    <footer>
      <span id={id + "-position"} aria-live="polite">{description}</span>
      {!opening.preview && <>
        <Button data-testid="taoffice-ppt-show-back" aria-disabled={!ready || (!scene.index && !scene.revealed)}
          onClick={back}><ChevronLeft size={14} aria-hidden="true" />{label("上一步", "Previous")}</Button>
        <Button data-testid="taoffice-ppt-show-next" aria-disabled={!ready}
          onClick={advance}>{label("下一步", "Next")}<ChevronRight size={14} aria-hidden="true" /></Button>
      </>}
    </footer>
  </ModalSurface>;
}
