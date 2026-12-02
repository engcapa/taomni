import { applyWordPageMap } from "./wordPagedLayout.js";
import { orientationKey } from "./wordFormatting.js";
import { wordPageLayout } from "./wordPageLayout.js";
import { WORD_PARAGRAPH_EDITOR, setWordParagraphSelection, wordParagraphEditor, wordParagraphSelection } from "./wordParagraphSelection.js";

const { React } = globalThis.__taomniHost;
const EAST_ASIAN_TEXT = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]/u;

export function useWordPagination({ document, model, workspace, base, draft, active, composing, engine }) {
  const [result, setResult] = React.useState(null);
  const restoreFocus = React.useRef(null);
  const { edits } = draft;
  const paginate = React.useRef(engine.paginate);
  paginate.current = engine.paginate;
  const layout = base && result?.base === base ? result.layout : base;

  React.useEffect(() => {
    if (!active || !base || composing) return;
    let current = true;
    const includesEastAsianText = EAST_ASIAN_TEXT.test(document.xml)
      || Array.from(edits).some(([key, value]) => typeof key === "number" && EAST_ASIAN_TEXT.test(value));
    const task = setTimeout(() => {
      void paginate.current(edits, includesEastAsianText, () => current).then((pages) => {
        if (!current) return;
        const orientationChanged = model.sections.some((_, index) => edits.has(orientationKey(index)));
        const natural = orientationChanged ? wordPageLayout(document, model, edits) : base;
        const measured = pages && applyWordPageMap(document, natural, pages, edits);
        const field = workspace.current?.ownerDocument.activeElement;
        if (field && workspace.current.contains(field) && field.matches(WORD_PARAGRAPH_EDITOR)) {
          const range = wordParagraphSelection(field);
          if (range) restoreFocus.current = { field, index: field.dataset.wordParagraph, ...range };
        }
        setResult({ base, layout: measured ?? natural });
      });
    }, edits.size ? 220 : 0);
    return () => { current = false; clearTimeout(task); };
  }, [active, base, composing, document, edits, model, workspace]);

  React.useLayoutEffect(() => {
    const previous = restoreFocus.current;
    restoreFocus.current = null;
    if (!previous || previous.field.isConnected) return;
    const windowDocument = workspace.current?.ownerDocument;
    if (windowDocument?.activeElement !== windowDocument?.body) return;
    const target = wordParagraphEditor(workspace.current, previous.index);
    if (!target) return;
    target.focus({ preventScroll: true });
    setWordParagraphSelection(target, previous.start, previous.end, previous.direction);
    target.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [layout, workspace]);

  return layout;
}
