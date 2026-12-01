import { WordFindText } from "./WordFind.jsx";
import { wordCssFontFamily } from "./wordTypography.js";

export function wordCharacterStyle({ bold, italic, underline, fontFamily, fontSizePt, color }) {
  return {
    fontFamily: wordCssFontFamily(fontFamily),
    fontSize: fontSizePt == null ? undefined : fontSizePt + "pt",
    color,
    fontWeight: bold ? "bold" : "normal",
    fontStyle: italic ? "italic" : undefined,
    textDecoration: underline ? "underline" : undefined,
  };
}

export function WordFormattedText({ runs, value, matches, activeMatch }) {
  if (!runs.length) return <WordFindText text={value} matches={matches} selected={activeMatch} />;
  let cursor = 0;
  return runs.map(({ text, marks }) => {
    const start = cursor;
    cursor += text.length;
    const selected = matches?.filter((match) => start < match.end && match.start < cursor)
      .map((match) => ({ ...match, start: Math.max(0, match.start - start), end: Math.min(text.length, match.end - start) }));
    return <span key={start} style={wordCharacterStyle(marks)} data-word-bold={marks.bold || undefined}>
      <WordFindText text={text} matches={selected} selected={activeMatch} />
    </span>;
  });
}
