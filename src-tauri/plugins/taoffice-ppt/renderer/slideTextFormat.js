import { diff } from "@codemirror/merge";
import { slideRunColor, slideRunFontFamily, validSlideFontColor, validSlideFontFamily } from "./slideTypography.js";

const properties = { bold: "b", italic: "i", underline: "u", strike: "strike" };
const offValues = { underline: "none", strike: "noStrike" };
const markNames = Object.keys(properties);
const runStyleNames = [...markNames, "fontSizePt", "fontFamily", "fontColor"];

export function redistributeText(spans, original, updated) {
  if (spans.length === 1) return [updated];
  let offset = 0;
  const ranges = spans.map(({ text }) => {
    const start = offset;
    offset += text.length;
    return { start, end: offset };
  });
  const replacements = spans.map(({ text }) => text);

  for (const change of [...diff(original, updated, { scanLimit: 512 })].reverse()) {
    const inserted = updated.slice(change.fromB, change.toB);
    const owner = ranges.findIndex(({ end }) => change.fromA < end);
    const first = owner < 0 ? ranges.length - 1 : owner;
    for (let index = first; index < ranges.length; index++) {
      const { start, end } = ranges[index];
      if (index > first && start >= change.toA) break;
      const localStart = Math.max(0, change.fromA - start);
      const localEnd = Math.min(end, change.toA) - start;
      const value = replacements[index];
      const insertion = index === first ? inserted : "";
      replacements[index] = value.slice(0, localStart) + insertion + value.slice(localEnd);
    }
  }
  return replacements;
}

export function slideEditText(paragraph, value) {
  return Array.isArray(value) ? value.map(({ text }) => text).join("") : value ?? paragraph.text;
}

function property(paragraph, index, name) {
  return paragraph.spans?.[index]?.run?.properties?.attributes[name]?.value ?? paragraph.defaults?.[name]?.value;
}

export function validSlideFontSize(points) {
  return Number.isFinite(points) && points >= 6 && points <= 200 && Number.isInteger(points * 2);
}

export function slideMark(paragraph, run, mark) {
  if (run[mark] !== undefined) return run[mark];
  const value = property(paragraph, run.span, properties[mark]);
  if (Object.hasOwn(offValues, mark)) return Boolean(value && value !== offValues[mark]);
  return value === "1" || value === "true";
}

export function slideRunPointSize(paragraph, run) {
  if (validSlideFontSize(run?.fontSizePt)) return run.fontSizePt;
  const size = Number(property(paragraph, run.span, "sz")) / 100;
  return size >= 1 && size <= 400 ? size : undefined;
}

function originalSlideRuns(paragraph, text) {
  if (!paragraph.spans) return [{ span: 0, text }];
  const strings = text === paragraph.text ? paragraph.spans.map(({ text }) => text)
    : redistributeText(paragraph.spans, paragraph.text, text);
  return strings.map((text, span) => ({ span, text }));
}

export function richSlideText(paragraph, value) {
  return Array.isArray(value) ? value : originalSlideRuns(paragraph, value ?? paragraph.text);
}

export function validStyledRuns(paragraph, runs) {
  let previous = -1;
  return runs.length <= 4096 && runs.every((part) => {
    if (!part || !Number.isInteger(part.span) || part.span < previous || !paragraph.spans[part.span]?.run?.end
      || typeof part.text !== "string" || /\p{Cs}/u.test(part.text)
      || markNames.some((mark) => part[mark] !== undefined && typeof part[mark] !== "boolean")
      || (part.fontSizePt !== undefined && !validSlideFontSize(part.fontSizePt))
      || (part.fontFamily !== undefined && !validSlideFontFamily(part.fontFamily))
      || (part.fontColor !== undefined && !validSlideFontColor(part.fontColor))) return false;
    previous = part.span;
    return true;
  });
}

export function canMarkSlideText(paragraph, text, range) {
  return !!range && !!paragraph.spans?.every(({ run }) => Number.isInteger(run?.end))
    && range.start < range.end && range.start >= 0 && range.end <= text.length
    && !/[\uDC00-\uDFFF]/u.test(text[range.start] ?? "") && !/[\uDC00-\uDFFF]/u.test(text[range.end] ?? "");
}

function sameRunStyle(a, b) {
  return a?.span === b.span && runStyleNames.every((name) => a[name] === b[name]);
}

export function hasRunOverride(run) {
  return runStyleNames.some((name) => run[name] !== undefined);
}

function compactSlideRuns(paragraph, runs) {
  const merged = [];
  for (const run of runs) {
    if (!run.text) continue;
    const last = merged.at(-1);
    if (sameRunStyle(last, run)) last.text += run.text;
    else merged.push({ ...run });
  }
  if (!merged.some(hasRunOverride)) {
    const text = slideEditText(paragraph, merged);
    const plain = originalSlideRuns(paragraph, text).filter((run) => run.text);
    if (merged.length === plain.length && merged.every((part, i) => part.span === plain[i].span && part.text === plain[i].text)) {
      return text;
    }
  }
  return merged;
}

export function slideSelectedMark(paragraph, runs, { start, end }, mark) {
  let offset = 0;
  let selected;
  for (const run of runs) {
    const next = offset + run.text.length;
    if (run.text && offset < end && next > start) {
      const value = slideMark(paragraph, run, mark);
      if (selected !== undefined && selected !== value) return "mixed";
      selected = value;
    }
    offset = next;
  }
  return selected ?? false;
}

function selectedRunValue(runs, { start, end }, read) {
  let offset = 0;
  let selected;
  let seen = false;
  for (const run of runs) {
    const next = offset + run.text.length;
    if (run.text && offset < end && next > start) {
      const value = read(run, run.text.slice(Math.max(0, start - offset), end - offset)) ?? null;
      if (seen && selected !== value) return "mixed";
      selected = value;
      seen = true;
    }
    offset = next;
  }
  return selected ?? null;
}

export function slideSelectedFontSize(paragraph, runs, range) {
  return selectedRunValue(runs, range, (run) => slideRunPointSize(paragraph, run));
}

export function slideSelectedFontFamily(paragraph, runs, range, typography) {
  return selectedRunValue(runs, range, (run, text) => slideRunFontFamily(paragraph, run, typography, text));
}

export function slideSelectedFontColor(paragraph, runs, range, typography) {
  return selectedRunValue(runs, range, (run) => {
    const fill = slideRunColor(paragraph, run, typography);
    return fill?.transforms.length ? JSON.stringify(fill) : fill?.value;
  });
}

function splitStyledRange(runs, range, apply) {
  let offset = 0;
  return runs.flatMap((run) => {
    const from = Math.max(0, range.start - offset);
    const to = Math.min(run.text.length, range.end - offset);
    offset += run.text.length;
    if (from >= to) return [run];
    const text = run.text.slice(from, to);
    const patch = apply(run, text);
    if (!patch) return [run];
    return [
      { ...run, text: run.text.slice(0, from) },
      { ...run, ...patch, text },
      { ...run, text: run.text.slice(to) },
    ];
  });
}

export function setSlideMark(paragraph, runs, range, mark, enabled) {
  const updated = splitStyledRange(runs, range, (run) => {
    if (slideMark(paragraph, run, mark) === enabled) return null;
    const baseline = slideMark(paragraph, { span: run.span }, mark);
    return { [mark]: baseline === enabled ? undefined : enabled };
  });
  return compactSlideRuns(paragraph, updated);
}

export function setSlideFontSize(paragraph, runs, range, sizePt) {
  if (!validSlideFontSize(sizePt)) throw new Error("Choose a font size between 6 and 200 pt.");
  const updated = splitStyledRange(runs, range, (run) => {
    if (slideRunPointSize(paragraph, run) === sizePt) return null;
    const baseline = slideRunPointSize(paragraph, { span: run.span });
    return { fontSizePt: baseline === sizePt ? undefined : sizePt };
  });
  return compactSlideRuns(paragraph, updated);
}

export function setSlideFontFamily(paragraph, runs, range, family, typography) {
  if (!validSlideFontFamily(family)) throw new Error("Choose a valid PowerPoint font.");
  const updated = splitStyledRange(runs, range, (run, text) => {
    if (run.fontFamily === family) return null;
    if (slideRunFontFamily(paragraph, run, typography, text) === family) return null;
    const baseline = slideRunFontFamily(paragraph, { span: run.span }, typography, text);
    return { fontFamily: baseline === family ? undefined : family };
  });
  return compactSlideRuns(paragraph, updated);
}

export function setSlideFontColor(paragraph, runs, range, color, typography) {
  if (!validSlideFontColor(color)) throw new Error("Choose a valid PowerPoint font color.");
  const updated = splitStyledRange(runs, range, (run) => {
    const current = slideRunColor(paragraph, run, typography);
    if (current?.value === color && !current.transforms.length) return null;
    const baseline = slideRunColor(paragraph, { span: run.span }, typography);
    return { fontColor: baseline?.value === color && !baseline.transforms.length ? undefined : color };
  });
  return compactSlideRuns(paragraph, updated);
}

export function replaceStyledSlideText(paragraph, previous, text) {
  if (!Array.isArray(previous)) return text;
  const values = redistributeText(previous, slideEditText(paragraph, previous), text);
  return compactSlideRuns(paragraph, previous.map((run, index) => ({ ...run, text: values[index] })));
}
