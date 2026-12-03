import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { DocumentTextInput } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentTextInput.jsx";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal.tsx";
import { editWordComment, editWordRevision } from "./docxPackage.js";
import { readWordRevisions } from "./wordRevisions.js";
import { MAX_PARAGRAPH_LENGTH } from "./wordXml.js";
import { MAX_WORD_COMMENT_AUTHOR_LENGTH, MAX_WORD_COMMENT_LENGTH, readWordComments } from "./wordComments.js";
import { setWordParagraphSelection, wordParagraphEditor } from "./wordParagraphSelection.js";

const { React } = globalThis.__taomniHost;

export function useWordReview({ document, draft, editing, active, workspace, label }) {
  const [selection, setSelection] = React.useState(null);
  const [request, setRequest] = React.useState(null);
  const [shown, setShown] = React.useState(null);
  const [decisionError, setDecisionError] = React.useState("");
  const [focusedComment, setFocusedComment] = React.useState(null);
  const panel = React.useId();
  const toggle = React.useRef(null);
  const revisionsToggle = React.useRef(null);
  const { available, items, error } = React.useMemo(() => readWordComments(document), [document]);
  const revisions = React.useMemo(() => readWordRevisions(document.xml), [document]);
  const canCommentRange = (range) => editing && available && !draft.saving && !!range
    && !range.revisions && range.start < range.end;
  const canTrackRange = (range) => editing && !draft.saving && !!range && !!range.trackable;
  const canAdd = selection?.document === document && canCommentRange(selection);
  const canTrack = selection?.document === document && canTrackRange(selection);

  React.useEffect(() => {
    if (!active) setRequest(null);
  }, [active]);

  React.useLayoutEffect(() => {
    if (focusedComment === null || shown !== "comments") return;
    const buttons = workspace.current?.querySelectorAll('[data-testid="taoffice-word-comment-locate"]');
    Array.from(buttons ?? []).find((button) => button.dataset.comment === focusedComment)?.focus();
    setFocusedComment(null);
  }, [focusedComment, shown, workspace]);

  function addComment(text, author) {
    if (draft.saving || request.document !== document) {
      throw new Error(label("选区已更改。请重新选择文字。", "The selection changed. Select the text again."));
    }
    const result = editWordComment(document, draft.edits, { ...request, text, author, date: new Date().toISOString() });
    if (!result || !draft.replaceEdits(result.edits)) {
      throw new Error(label("无法批注此选区。请重新选择文字。", "Could not comment on this range. Select the text again."));
    }
    setRequest(null);
    setShown("comments");
    setFocusedComment(result.id);
  }

  function addChange(text, author) {
    if (draft.saving || request.document !== document) {
      throw new Error(label("选区已更改。请重新选择文字。", "The selection changed. Select the text again."));
    }
    const result = editWordRevision(document, draft.edits, { ...request, text, author: author.trim(), date: new Date().toISOString() });
    if (!result || !draft.replaceEdits(result.edits)) {
      throw new Error(label("无法为所选文字记录修订。", "Could not track a change on this text."));
    }
    setRequest(null);
    setDecisionError("");
    setShown("revisions");
  }

  function resolve(item, accept) {
    if (!active || !editing || draft.saving || !item.available) return;
    setDecisionError("");
    try {
      const result = editWordRevision(document, draft.edits, { ...item, accept });
      if (!result || !draft.replaceEdits(result.edits)) {
        throw new Error(label("无法处理此修订。", "Could not resolve this change."));
      }
      requestAnimationFrame(() => {
        if (documentFocusLost(workspace.current)) {
          workspace.current?.querySelector(':is([data-testid="taoffice-word-revision-accept"]:enabled, [data-testid="taoffice-word-revisions-close"])')?.focus();
        }
      });
    } catch (failure) {
      setDecisionError(failure?.message ?? String(failure));
    }
  }

  function locate(anchor) {
    const field = wordParagraphEditor(workspace.current, anchor.index);
    if (!field) return;
    field.focus();
    setWordParagraphSelection(field, anchor.start, anchor.end);
  }

  function closePane() {
    setShown(null);
    const opener = shown === "revisions" ? revisionsToggle.current : toggle.current;
    if (opener) opener.focus();
    else workspace.current?.closest(".taoffice-word-content")?.querySelector('[role="tab"][aria-selected="true"]')?.focus();
  }

  const groups = [{
    label: label("批注", "Comments"),
    content: <>
      <Button data-testid="taoffice-word-comment-new" disabled={!canAdd} onClick={(event) =>
        setRequest({ ...selection, kind: "comment", opener: event.currentTarget })}>
        {label("新建批注…", "New comment…")}
      </Button>
      <Button ref={toggle} data-testid="taoffice-word-comments-toggle" aria-expanded={shown === "comments"} aria-controls={panel}
        onClick={() => setShown(shown === "comments" ? null : "comments")}>{label("显示批注", "Show comments")}</Button>
    </>,
  }, {
    label: label("修订", "Changes"),
    content: <>
      <Button data-testid="taoffice-word-track-change" disabled={!canTrack} onClick={(event) =>
        setRequest({ ...selection, kind: "revision", opener: event.currentTarget })}>
        {label("记录修订…", "Track change…")}
      </Button>
      <Button ref={revisionsToggle} data-testid="taoffice-word-revisions-toggle" aria-expanded={shown === "revisions"}
        aria-controls={panel} onClick={() => setShown(shown === "revisions" ? null : "revisions")}>
        {label("显示修订", "Show changes")}
      </Button>
    </>,
  }];
  const isComment = request?.kind === "comment";
  const showChanges = shown === "revisions";
  return {
    groups,
    select(range) { setSelection(range ? { ...range, document } : null); },
    canComment: canCommentRange,
    canTrackChange: canTrackRange,
    openComment(range, opener) {
      if (canCommentRange(range)) setRequest({ ...range, document, kind: "comment", opener });
    },
    openTrackChange(range, opener) {
      if (canTrackRange(range)) setRequest({ ...range, document, kind: "revision", opener });
    },
    dialog: active && request && <ReviewDialog returnFocus={request.opener} selected={request.selectedText}
      comment={isComment} saving={draft.saving} add={isComment ? addComment : addChange} cancel={() => setRequest(null)} label={label} />,
    pane: <aside id={panel} className="taoffice-word-review-pane" data-testid={showChanges ? "taoffice-word-revisions" : "taoffice-word-comments"}
      hidden={!shown} aria-label={showChanges ? label("修订", "Changes") : label("批注", "Comments")} onKeyDown={(event) => {
        if (event.key === "Escape" && !event.defaultPrevented && !event.nativeEvent.isComposing) {
          event.preventDefault();
          event.stopPropagation();
          closePane();
        }
      }}>
      {shown === "comments" && <>
        <Button onClick={closePane} data-testid="taoffice-word-comments-close">{label("关闭批注", "Close comments")}</Button>
        {error && <p role="alert">{error}</p>}
        {!error && !items.length && <p role="status">{label("暂无批注。", "No comments.")}</p>}
        <ul>{items.map((item) => <li key={item.id} data-testid="taoffice-word-comment" data-comment={item.id}>
          <strong>{item.author}</strong>
          <p>{item.text}</p>
          {item.anchor && <Button data-testid="taoffice-word-comment-locate" data-comment={item.id}
            disabled={!editing} onClick={() => locate(item.anchor)}>{label("定位到批注", "Go to comment")}</Button>}
        </li>)}</ul>
      </>}
      {showChanges && <RevisionList items={revisions} error={decisionError} disabled={!editing || draft.saving}
        resolve={resolve} close={closePane} label={label} />}
    </aside>,
  };
}

function documentFocusLost(region) {
  return region && region.ownerDocument.activeElement === region.ownerDocument.body;
}

function RevisionList({ items, error, disabled, resolve, close, label }) {
  return <>
    <Button data-testid="taoffice-word-revisions-close" onClick={close}>{label("关闭修订", "Close changes")}</Button>
    {error && <p role="alert">{error}</p>}
    {!items.length && <p role="status">{label("没有待审阅的修订。", "No changes to review.")}</p>}
    <ul>{items.map((item, position) => <li key={`${item.index}/${item.kind}/${item.id}/${position}`}
      data-testid="taoffice-word-revision" data-kind={item.kind} data-paragraph={item.index}>
      <strong>{item.kind === "ins" ? label("插入", "Insertion") : label("删除", "Deletion")}{item.author ? ` · ${item.author}` : ""}</strong>
      <p>{item.text}</p>
      <div className="taoffice-word-review-actions">
        <Button data-testid="taoffice-word-revision-accept" disabled={disabled || !item.available} onClick={() => resolve(item, true)}>
          {label("接受", "Accept")}
        </Button>
        <Button data-testid="taoffice-word-revision-reject" disabled={disabled || !item.available} onClick={() => resolve(item, false)}>
          {label("拒绝", "Reject")}
        </Button>
      </div>
    </li>)}</ul>
  </>;
}

function ReviewDialog({ returnFocus, selected, comment, saving, add, cancel, label }) {
  const [text, setText] = React.useState("");
  const [author, setAuthor] = React.useState("Taomni");
  const [error, setError] = React.useState("");
  const prefix = comment ? "taoffice-word-comment" : "taoffice-word-track";
  const empty = comment ? !text.trim() : selected === text;

  function submit() {
    try {
      add(text, author);
    } catch (reason) {
      setError(reason?.message ?? String(reason));
    }
  }

  return <Modal title={comment ? label("新建批注", "New comment") : label("记录修订", "Track change")} testId={`${prefix}-dialog`}
    initialFocus={`[data-testid="${prefix}-text"]`} returnFocus={returnFocus} onCancel={cancel}
    footer={<>
      <Button data-testid={`${prefix}-cancel`} onClick={cancel}>{label("取消", "Cancel")}</Button>
      <Button data-testid={`${prefix}-add`} variant="primary" disabled={saving || empty || !author.trim()}
        onClick={submit}>{comment ? label("添加批注", "Add comment") : label("记录修订", "Record change")}</Button>
    </>}>
    {selected && <blockquote className="taoffice-word-comment-quote" data-testid={`${prefix}-range`}>{selected}</blockquote>}
    <label className="taoffice-word-review-field">{comment ? label("批注", "Comment") : label("替换文字", "Replacement text")}
      <DocumentTextInput as={comment ? "textarea" : "input"} className="taomni-input" data-testid={`${prefix}-text`} rows={comment ? 4 : undefined}
        value={text} onEdit={setText} maxLength={comment ? MAX_WORD_COMMENT_LENGTH : MAX_PARAGRAPH_LENGTH} />
    </label>
    {!comment && selected && <p>{label("留空可记录删除。", "Leave the replacement empty to record a deletion.")}</p>}
    <label className="taoffice-word-review-field">{label("作者", "Author")}
      <DocumentTextInput className="taomni-input" data-testid={`${prefix}-author`} value={author}
        onEdit={setAuthor} maxLength={MAX_WORD_COMMENT_AUTHOR_LENGTH} />
    </label>
    {error && <p role="alert" className="taoffice-word-feedback">{error}</p>}
  </Modal>;
}
