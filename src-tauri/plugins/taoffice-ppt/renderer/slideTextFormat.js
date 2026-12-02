import { diff } from "@codemirror/merge";

const properties = { bold: "b", italic: "i" };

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

export function slideMark(paragraph, run, mark) {
  const value = property(paragraph, run.span, properties[mark]);
  return run[mark] ?? (value === "1" || value === "true");
}

export function slideRunPointSize(paragraph, run) {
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
      || Object.keys(properties).some((mark) => part[mark] !== undefined && typeof part[mark] !== "boolean")) return false;
    previous = part.span;
    return true;
  });
}

export function canMarkSlideText(paragraph, text, range) {
  return !!range && !!paragraph.spans?.every(({ run }) => Number.isInteger(run?.end))
    && range.start < range.end && range.start >= 0 && range.end <= text.length
    && !/[\uDC00-\uDFFF]/u.test(text[range.start] ?? "") && !/[\uDC00-\uDFFF]/u.test(text[range.end] ?? "");
}

function compactSlideRuns(paragraph, runs) {
  const merged = [];
  for (const run of runs) {
    if (!run.text) continue;
    const last = merged.at(-1);
    if (last?.span === run.span && last.bold === run.bold && last.italic === run.italic) last.text += run.text;
    else merged.push({ ...run });
  }
  if (!merged.some(({ bold, italic }) => bold !== undefined || italic !== undefined)) {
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

export function setSlideMark(paragraph, runs, range, mark, enabled) {
  let offset = 0;
  const updated = runs.flatMap((run) => {
    const from = Math.max(0, range.start - offset);
    const to = Math.min(run.text.length, range.end - offset);
    offset += run.text.length;
    if (from >= to || slideMark(paragraph, run, mark) === enabled) return [run];
    const baseline = slideMark(paragraph, { span: run.span }, mark);
    return [
      { ...run, text: run.text.slice(0, from) },
      { ...run, text: run.text.slice(from, to), [mark]: baseline === enabled ? undefined : enabled },
      { ...run, text: run.text.slice(to) },
    ];
  });
  return compactSlideRuns(paragraph, updated);
}

export function replaceStyledSlideText(paragraph, previous, text) {
  if (!Array.isArray(previous)) return text;
  const values = redistributeText(previous, slideEditText(paragraph, previous), text);
  return compactSlideRuns(paragraph, previous.map((run, index) => ({ ...run, text: values[index] })));
}
