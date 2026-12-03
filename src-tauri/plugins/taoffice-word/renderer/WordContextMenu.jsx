const { React } = globalThis.__taomniHost;
const { useId, useState } = React;

const ALIGNMENTS = [
  { key: "L", value: "left", zh: "左对齐", en: "Align left" },
  { key: "E", value: "center", zh: "居中", en: "Center" },
  { key: "R", value: "right", zh: "右对齐", en: "Align right" },
  { key: "J", value: "both", zh: "两端对齐", en: "Justify" },
];

export function wordContextMenuAvailable() {
  return Boolean(globalThis.__taomniHost.ui?.AnchoredMenu);
}

export function sanitizePictureFilename(picture) {
  const raw = picture?.path?.split("/").at(-1) || picture?.alt || "picture.png";
  const cleaned = raw.replace(/[<>:"/\\|?*\u0000-\u001f]+/gu, "_").trim() || "picture.png";
  if (picture?.src?.startsWith("data:image/svg+xml") && /\.(?:wmf|emf)$/iu.test(cleaned)) {
    return `${cleaned}.svg`;
  }
  return cleaned;
}

export function triggerPictureDownload(picture, ownerDocument = document) {
  if (!picture?.src || !ownerDocument?.body) return false;
  const link = ownerDocument.createElement("a");
  link.href = picture.src;
  link.download = sanitizePictureFilename(picture);
  link.rel = "noopener";
  link.style.display = "none";
  ownerDocument.body.append(link);
  link.click();
  link.remove();
  return true;
}

// Context menu for Word body paragraphs, table cells, and inline pictures.
export function WordContextMenu({ request, close, commands, label, platform }) {
  const Menu = globalThis.__taomniHost.ui?.AnchoredMenu;
  const [point, setPoint] = useState(null);
  const id = useId();
  if (!Menu || !request) return null;

  const mod = platform === "macos" ? "⌘" : "Ctrl+";
  const alignDisabled = request.readOnly || commands.saving || !request.paragraph;
  const alignItem = {
    label: request.kind === "table" ? label("单元格对齐方式", "Cell alignment") : label("段落对齐", "Alignment"),
    testId: "taoffice-word-context-align",
    disabled: alignDisabled,
    disabledReason: alignDisabled
      ? label("当前对象不可更改对齐方式。", "Alignment cannot be changed for this target.")
      : undefined,
    openOnClick: true,
    children: ALIGNMENTS.map(({ key, value, zh, en }) => ({
      label: label(zh, en),
      shortcut: mod + key,
      role: "menuitemradio",
      checked: commands.alignment === value,
      disabled: alignDisabled,
      testId: `taoffice-word-context-align-${value}`,
      onClick: () => commands.align(value),
    })),
  };

  let items;
  let ariaLabel;
  if (request.kind === "picture") {
    ariaLabel = label("图片操作", "Picture actions");
    items = [
      {
        label: label("插入题注", "Insert caption"),
        testId: "taoffice-word-context-caption",
        disabled: !commands.canCaption,
        disabledReason: !commands.canCaption
          ? label("此图片所在段落不可拆分。", "This picture paragraph cannot be split.")
          : undefined,
        onClick: commands.insertCaption,
      },
      {
        label: label("另存为图片…", "Save picture as…"),
        testId: "taoffice-word-context-save-picture",
        disabled: !request.picture?.src,
        onClick: commands.savePicture,
      },
      { label: "", separator: true },
      alignItem,
    ];
  } else {
    const hasSelection = request.range && request.range.end > request.range.start;
    const boldState = commands.markState("bold");
    const italicState = commands.markState("italic");
    const underlineState = commands.markState("underline");
    const noSelectionReason = label("请先选择文字。", "Select text first.");
    const readOnlyReason = request.paragraph?.revisions
      ? label("请先在审阅中处理修订。", "Resolve tracked changes in Review first.")
      : label("当前内容为只读。", "This content is read-only.");
    ariaLabel = request.kind === "table"
      ? label("表格单元格操作", "Table cell actions")
      : label("段落操作", "Paragraph actions");
    items = [
      {
        label: label("复制", "Copy"),
        shortcut: mod + "C",
        testId: "taoffice-word-context-copy",
        disabled: !hasSelection,
        disabledReason: !hasSelection ? noSelectionReason : undefined,
        onClick: commands.copy,
      },
      {
        label: label("剪切", "Cut"),
        shortcut: mod + "X",
        testId: "taoffice-word-context-cut",
        disabled: !hasSelection || request.readOnly || commands.saving,
        disabledReason: request.readOnly ? readOnlyReason : (!hasSelection ? noSelectionReason : undefined),
        onClick: commands.cut,
      },
      {
        label: label("粘贴", "Paste"),
        shortcut: mod + "V",
        testId: "taoffice-word-context-paste",
        disabled: request.readOnly || commands.saving,
        disabledReason: request.readOnly ? readOnlyReason : undefined,
        onClick: commands.paste,
      },
      {
        label: request.kind === "table" ? label("全选单元格", "Select cell") : label("全选段落", "Select paragraph"),
        shortcut: mod + "A",
        testId: "taoffice-word-context-select-all",
        disabled: !request.value?.length,
        onClick: commands.selectAll,
      },
      { label: "", separator: true },
      {
        label: label("加粗", "Bold"),
        shortcut: mod + "B",
        testId: "taoffice-word-context-bold",
        checked: boldState === true,
        disabled: boldState == null || commands.saving,
        disabledReason: boldState == null ? (request.readOnly ? readOnlyReason : noSelectionReason) : undefined,
        onClick: () => commands.toggleMark("bold"),
      },
      {
        label: label("斜体", "Italic"),
        shortcut: mod + "I",
        testId: "taoffice-word-context-italic",
        checked: italicState === true,
        disabled: italicState == null || commands.saving,
        disabledReason: italicState == null ? (request.readOnly ? readOnlyReason : noSelectionReason) : undefined,
        onClick: () => commands.toggleMark("italic"),
      },
      {
        label: label("下划线", "Underline"),
        shortcut: mod + "U",
        testId: "taoffice-word-context-underline",
        checked: underlineState === true,
        disabled: underlineState == null || commands.saving,
        disabledReason: underlineState == null ? (request.readOnly ? readOnlyReason : noSelectionReason) : undefined,
        onClick: () => commands.toggleMark("underline"),
      },
      { label: "", separator: true },
      alignItem,
      ...(request.isBullet ? [
        {
          label: label("增加缩进", "Increase indent"),
          testId: "taoffice-word-context-indent-increase",
          disabled: !commands.indent.canIncrease,
          onClick: commands.indent.increase,
        },
        {
          label: label("减少缩进", "Decrease indent"),
          testId: "taoffice-word-context-indent-decrease",
          disabled: !commands.indent.canDecrease,
          onClick: commands.indent.decrease,
        },
      ] : []),
      { label: "", separator: true },
      {
        label: label("插入批注…", "Insert comment…"),
        testId: "taoffice-word-context-comment",
        disabled: !commands.canComment,
        disabledReason: !commands.canComment ? (request.readOnly ? readOnlyReason : noSelectionReason) : undefined,
        onClick: commands.openComment,
      },
      ...(request.kind === "body" ? [{
        label: label("记录修订…", "Track change…"),
        testId: "taoffice-word-context-track-change",
        disabled: !commands.canTrackChange,
        disabledReason: !commands.canTrackChange ? readOnlyReason : undefined,
        onClick: commands.openTrackChange,
      }] : []),
    ];
  }

  return <>
    {request.point && <span ref={setPoint} aria-hidden="true" style={{
      position: "fixed", left: request.point.x, top: request.point.y, width: 0, height: 0, pointerEvents: "none",
    }} />}
    {(!request.point || point) && <Menu id={id} anchor={{ current: point ?? request.trigger }}
      ariaLabel={ariaLabel} testId="taoffice-word-context-menu" items={items}
      onClose={(reason) => {
        close();
        if (reason === "escape") commands.restoreFocus();
      }} />}
  </>;
}
