import { findWordText, groupWordMatches, replaceWordMatches, wordEditingSearchBlocks } from "./wordFindText.js";
import { highlightWordPreview, wordPreviewSearchBlocks } from "./wordFindPreview.js";

const { React } = globalThis.__taomniHost;
const { useEffect, useLayoutEffect, useMemo, useRef, useState } = React;
const blockIdentity = (block) => block.paragraph?.id ?? block.anchor;

export function useWordFind({ active, platform, workspace, previewFrame, layout, draft, canReplace: replaceAllowed = false, onReplace, label }) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [term, setTerm] = useState("");
  const [replacement, setReplacement] = useState("");
  const [showReplace, setShowReplace] = useState(false);
  const [position, setPosition] = useState(null);
  const [notice, setNotice] = useState(null);
  const [previewDocument, setPreviewDocument] = useState(null);
  const origin = useRef(null);
  const input = useRef(null);
  const panel = useRef(null);
  const previewMarks = useRef(null);
  const previousMark = useRef([]);
  const wanted = query.trim();
  const pending = wanted !== term;

  useEffect(() => {
    if (!open || !pending) return;
    const task = window.setTimeout(() => setTerm(wanted), 150);
    return () => window.clearTimeout(task);
  }, [open, pending, wanted]);

  const result = useMemo(() => {
    if (!open || !term || pending) return findWordText([], "");
    const blocks = layout ? wordEditingSearchBlocks(layout.pages, draft.edits) : wordPreviewSearchBlocks(previewDocument);
    return findWordText(blocks, term);
  }, [open, term, pending, layout, draft.edits, previewDocument]);
  const { matches, truncated } = result;
  const index = position?.term === term ? Math.max(0, matches.findIndex((match) =>
    blockIdentity(match.block) === position.anchor && match.start === position.start && match.end === position.end)) : 0;
  const current = matches[index];
  const highlights = useMemo(() => layout ? groupWordMatches(matches) : null, [layout, matches]);
  const canReplace = (match) => !!match?.block.paragraph && !match.block.paragraph.revisions;
  const replaceable = matches.some(canReplace);

  useLayoutEffect(() => {
    if (open) input.current?.focus();
  }, [open]);

  useLayoutEffect(() => {
    if (layout || !previewDocument || !matches.length) return;
    const decorations = highlightWordPreview(matches);
    previewMarks.current = decorations.marks;
    return () => { previewMarks.current = null; decorations.clear(); };
  }, [layout, previewDocument, matches]);

  useLayoutEffect(() => {
    for (const mark of previousMark.current) delete mark.dataset.wordFindCurrent;
    previousMark.current = previewMarks.current?.get(index) ?? [];
    if (!current || !active) return;
    for (const mark of previousMark.current) mark.dataset.wordFindCurrent = "";
    const selected = layout ? workspace.current?.querySelector("[data-word-find-current]") : previousMark.current[0];
    selected?.scrollIntoView({ block: "center", inline: "nearest" });
  }, [current, index, layout, workspace, active]);

  function setSearch(value) {
    setQuery(value);
    if (value.trim() !== wanted) setPosition(null);
    setNotice(null);
    if (!value.trim()) setTerm("");
  }

  function launch(element, replace = false) {
    if (!open) {
      origin.current = element;
      setOpen(true);
    } else {
      input.current?.focus();
    }
    if (replace) setShowReplace(true);
  }

  function dismiss() {
    setOpen(false);
    setQuery("");
    setTerm("");
    setPosition(null);
    setReplacement("");
    setShowReplace(false);
    setNotice(null);
    const target = origin.current;
    (target?.isConnected && target.getClientRects().length ? target : workspace.current)?.focus();
    origin.current = null;
  }

  function keyboard(event) {
    const native = event.nativeEvent ?? event;
    if (!active || event.defaultPrevented || native.isComposing || native.keyCode === 229
      || event.target.closest?.('[role="dialog"]')) return false;
    const mac = platform === "macos";
    const mod = mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    const key = event.key.toLowerCase();
    if (mod && !event.altKey && !event.shiftKey && key === "f") {
      event.preventDefault();
      event.stopPropagation();
      launch(event.target.ownerDocument === document ? document.activeElement : previewFrame.current);
      return true;
    }
    // Preserve macOS Cmd+H (Hide application); use Shift+Cmd+H on macOS and Ctrl+H elsewhere.
    const replaceChord = mac ? event.metaKey && !event.ctrlKey && event.shiftKey : event.ctrlKey && !event.metaKey && !event.shiftKey;
    if (replaceAllowed && replaceChord && !event.altKey && key === "h") {
      event.preventDefault();
      event.stopPropagation();
      onReplace?.();
      launch(event.target.ownerDocument === document ? document.activeElement : previewFrame.current, true);
      return true;
    }
    if (open && event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      if (event.target === input.current && query) setSearch("");
      else dismiss();
      return true;
    }
    return false;
  }

  const handleKey = useRef(keyboard);
  handleKey.current = keyboard;
  useEffect(() => {
    if (!active || !previewDocument || layout) return;
    const listener = (event) => handleKey.current(event);
    previewDocument.addEventListener("keydown", listener);
    return () => previewDocument.removeEventListener("keydown", listener);
  }, [active, previewDocument, layout]);

  function move(direction) {
    if (matches.length < 2) return;
    setNotice(null);
    const next = matches[(index + direction + matches.length) % matches.length];
    setPosition({ term, anchor: blockIdentity(next.block), start: next.start, end: next.end });
  }

  function replace(all) {
    if (!layout || !current || (all && (truncated || !replaceable)) || (!all && !canReplace(current))) return;
    const outcome = replaceWordMatches(all ? matches : [current], replacement, draft.edits);
    if (!outcome) {
      setNotice({ alert: true, text: label("替换后的段落超出 4096 字符或含无效字符。", "The replacement would exceed 4096 characters in a paragraph or insert unsupported characters.") });
      return;
    }
    const count = outcome.replaced;
    if (count && draft.replaceEdits(outcome.edits)) {
      setPosition(null);
      input.current?.focus();
      setNotice({ text: label("已替换 " + count + " 处。", "Replaced " + count + (count === 1 ? " match." : " matches.")) });
    }
  }

  return {
    open, input, panel, query, setSearch, move, dismiss, launch, keyboard,
    previewLoaded: () => setPreviewDocument(previewFrame.current?.contentDocument ?? null),
    hits: matches.length, index, highlights, truncated, pending, notice,
    showReplace: !!layout && showReplace, toggleReplace: () => setShowReplace((value) => !value),
    replacement, setReplacement, replace, replaceCurrent: !!layout && canReplace(current),
    replaceAll: !!layout && replaceable && !truncated,
    contains: (target) => panel.current?.contains(target),
  };
}
