export const MIN_SLIDE_ZOOM = 10;
export const MAX_SLIDE_ZOOM = 400;
export const SLIDE_ZOOM_STEP = 10;

const EMU_PER_CSS_PIXEL = 9525;

export function slideSize(widthEmu, heightEmu) {
  return { width: widthEmu / EMU_PER_CSS_PIXEL, height: heightEmu / EMU_PER_CSS_PIXEL };
}

export function clampSlideZoom(percent) {
  return Math.min(MAX_SLIDE_ZOOM, Math.max(MIN_SLIDE_ZOOM, Math.round(percent)));
}

export function fitSlideZoom(slide, viewport) {
  const percent = Math.min(viewport.width / slide.width, viewport.height / slide.height) * 100;
  return Math.min(MAX_SLIDE_ZOOM, percent < 1 ? percent : Math.floor(percent));
}

export function stepSlideZoom(percent, direction) {
  const tick = percent / SLIDE_ZOOM_STEP;
  const next = direction < 0 ? Math.ceil(tick) - 1 : Math.floor(tick) + 1;
  return clampSlideZoom(next * SLIDE_ZOOM_STEP);
}
