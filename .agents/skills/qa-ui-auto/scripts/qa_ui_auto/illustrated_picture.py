"""Observe the embedded picture after layout, independently of package metadata."""
from .steps.assertions import assert_readonly_result

READ_METAFILES = """() => {
  const pictures = [...document.querySelectorAll('.taoffice-word-sheet img.taoffice-word-picture')];
  if (pictures.length !== 5) return false;
  // OOXML wp:extent for each drawing in the public VariousPictures original.
  const frames = [[181,194], [130,92], [256,179], [226,137], [192,176]];
  for (const [index, image] of pictures.entries()) {
    const [width, height] = frames[index];
    if (!image.complete || !image.naturalWidth || Math.abs(image.offsetWidth - width) > 1
      || Math.abs(image.offsetHeight - height) > 1) return false;
    const canvas = document.createElement('canvas');
    canvas.width = 96;
    canvas.height = 64;
    const ctx = canvas.getContext('2d');
    ctx.drawImage(image, 0, 0, 96, 64);
    const pixels = ctx.getImageData(0, 0, 96, 64).data;
    let ink = 0;
    for (let i = 0; i < pixels.length; i += 4) {
      if (pixels[i+3] > 120 && Math.min(pixels[i],pixels[i+1],pixels[i+2]) < 160) ink++;
    }
    if (ink < 100) return false;
  }
  return true;
}"""

READ_GROUPS = """() => {
  const slide = document.querySelector('.taoffice-ppt-canvas img[data-image-ready="true"]');
  if (!slide?.naturalWidth) return false;
  const canvas = document.createElement('canvas');
  canvas.width = 200;
  canvas.height = 150;
  const ctx = canvas.getContext('2d');
  ctx.drawImage(slide, 0, 0, 200, 150);
  function blue(x,y,width,height) {
    const rgba = ctx.getImageData(x,y,width,height).data;
    let ink = 0;
    for (let i=0;i<rgba.length;i+=4) {
      if (rgba[i+2] > 135 && rgba[i+2] > rgba[i]+70 && rgba[i+2] > rgba[i+1]+70) ink++;
    }
    return ink;
  }
  return blue(135,53,30,31) > 75 && blue(150,80,45,41) > 230 && blue(0,110,11,35) < 5;
}"""

READ_PIXELS = """() => {
  const slide = document.querySelector('.taoffice-ppt-canvas img[data-image-ready="true"]');
  const inline = document.querySelector('.taoffice-word-sheet img.taoffice-word-picture');
  const image = slide || inline;
  if (!image?.naturalWidth || !image.getBoundingClientRect().width) return false;
  if (inline && (inline.naturalWidth !== 96 || inline.naturalHeight !== 64 ||
      Math.abs(inline.getBoundingClientRect().width - 144) > 1 ||
      Math.abs(inline.getBoundingClientRect().height - 96) > 1)) return false;
  if (inline) {
    const field = inline.closest('[contenteditable]');
    if (!field) return false;
    const before = document.createRange();
    const after = document.createRange();
    before.selectNodeContents(field);
    after.selectNodeContents(field);
    before.setEndBefore(inline);
    after.setStartAfter(inline);
    if (before.toString() !== "Before " || !after.toString().startsWith(" after")) return false;
  }
  const canvas = document.createElement('canvas');
  canvas.width = 400;
  canvas.height = slide ? 300 : 267;
  const ctx = canvas.getContext('2d');
  ctx.drawImage(image, 0, 0, canvas.width, canvas.height);
  const data = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
  let teal = 0, purple = 0;
  for (let i = 0; i < data.length; i += 4) {
    if (data[i] === 14 && data[i+1] === 116 && data[i+2] === 144) teal++;
    if (data[i] === 126 && data[i+1] === 34 && data[i+2] === 206) purple++;
  }
  return teal > 100 && purple > 100;
}"""


def observation(args):
    return {"metafiles": READ_METAFILES, "groups": READ_GROUPS, None: READ_PIXELS}[args]


def browser(ctx, args):
    if not ctx.dry_run:
        assert_readonly_result({"timeout_sec": 20}, lambda: ctx.page.evaluate(observation(args)))


def native(ctx, args):
    if not getattr(ctx, "dry_run", False):
        assert_readonly_result({"timeout_sec": 20}, lambda: ctx.session.execute(f"return ({observation(args)})();"))
    return "Read illustrated picture pixels from the document surface"
