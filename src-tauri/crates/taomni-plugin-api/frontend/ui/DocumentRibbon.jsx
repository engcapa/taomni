import { WorkspaceFileSlot } from "./WorkspaceFileSlot.js";
import { ChevronDown, ChevronUp, ChevronsRight, Loader2, Redo2, Save, Undo2 } from "lucide-react";
import { Button } from "./Button";
import { IconButton } from "./IconButton";
import { SectionTabs, sectionTab } from "./SectionTabs";
import { countFittingRibbonGroups } from "./documentRibbonLayout";
import styles from "./documentRibbon.css?inline";
import tabStyles from "./documentRibbonTabs.css?inline";

const { React } = globalThis.__taomniHost;
const focusableCommand = 'button:enabled, input:enabled, select:enabled, textarea:enabled, [tabindex="0"]';

export function DocumentRibbon({ name, platform, label, draft, canSave, onSave, saveLabel, groupsByTab, saveTestId, copy, testId, menuGroups = [], editMenuItems = [] }) {
  const id = React.useId();
  const [tab, setTab] = React.useState(groupsByTab[0].id);
  const [expanded, setExpanded] = React.useState(true);
  const [moreOpen, setMoreOpen] = React.useState(false);
  const [layout, setLayout] = React.useState(null);
  const activeTab = React.useRef(null);
  const activeCommands = React.useRef(null);
  const restoreRibbonFocus = React.useRef(false);
  const moreButton = React.useRef(null);
  const morePanel = React.useRef(null);
  const selected = groupsByTab.find((entry) => entry.id === tab) ?? groupsByTab[0];
  const fileGroup = selected.id === "home" && saveTestId;
  const groupCount = selected.groups.length + Number(Boolean(fileGroup));
  const visibleGroups = layout?.tab === selected.id ? Math.min(layout.count, groupCount) : groupCount;
  const hasMore = visibleGroups < groupCount;
  const showMore = expanded && hasMore && moreOpen;
  const command = platform === "macos" ? "⌘" : "Ctrl+";
  const redoChord = platform === "macos" ? "⌘⇧Z" : "Ctrl+Y";
  const status = draft.saving ? label("正在保存…", "Saving…")
    : draft.dirty ? label("有未保存的更改", "Unsaved changes")
      : label("无待保存更改", "No unsaved changes");
  const undo = label("撤销", "Undo");
  const redo = label("重做", "Redo");
  const unavailable = label("无可撤销或重做的操作。", "No edits to undo or redo.");

  function showTab(next) {
    setTab(next);
    setExpanded(true);
    setMoreOpen(false);
  }

  function closeMoreOnEscape(event) {
    if (event.key !== "Escape" || !showMore || event.nativeEvent.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    event.stopPropagation();
    setMoreOpen(false);
    moreButton.current?.focus();
  }

  React.useLayoutEffect(() => {
    if (!restoreRibbonFocus.current) return;
    restoreRibbonFocus.current = false;
    (moreButton.current ?? activeTab.current)?.focus({ preventScroll: true });
  }, [hasMore, visibleGroups]);

  React.useLayoutEffect(() => {
    const commands = activeCommands.current;
    if (!expanded || !commands) return;
    const owner = commands.ownerDocument;
    const view = owner.defaultView;
    const groups = Array.from(commands.querySelectorAll(":scope > .taoffice-ribbon-group, :scope > .taoffice-ribbon-overflow > .taoffice-ribbon-group"));
    function fit() {
      if (!commands.clientWidth) return;
      const { paddingInlineStart, paddingInlineEnd } = view.getComputedStyle(commands);
      const available = commands.clientWidth - parseFloat(paddingInlineStart) - parseFloat(paddingInlineEnd);
      const next = countFittingRibbonGroups(available, groups.map((group) => group.getBoundingClientRect().width));
      if (next === visibleGroups) return;
      const focused = owner.activeElement;
      const index = groups.findIndex((group) => group.contains(focused));
      if (focused === moreButton.current || index >= Math.min(next, visibleGroups)) {
        restoreRibbonFocus.current = true;
      }
      setMoreOpen(false);
      setLayout({ tab: selected.id, count: next });
    }
    const resize = new view.ResizeObserver(fit);
    resize.observe(commands);
    groups.forEach((group) => resize.observe(group));
    fit();
    return () => resize.disconnect();
  }, [expanded, groupCount, selected.id, visibleGroups]);

  React.useLayoutEffect(() => {
    const panel = morePanel.current;
    const button = moreButton.current;
    if (!showMore || !panel || !button) return;
    const owner = button.ownerDocument;
    const view = owner.defaultView;
    const ownedMenuTriggers = () => Array.from(panel.querySelectorAll('[aria-haspopup="menu"][aria-controls]'));
    const first = Array.from(panel.querySelectorAll(focusableCommand)).find((element) =>
      element.getClientRects().length && view.getComputedStyle(element).visibility === "visible"
      && element.getAttribute("aria-disabled") !== "true");
    (first ?? panel).focus({ preventScroll: true });
    function dismiss(event) {
      const target = event.target;
      if (target.closest?.('[role="dialog"], [role="alertdialog"], dialog[open]')) return;
      const list = target.closest?.('[role="listbox"][aria-labelledby]');
      if (list && panel.contains(owner.getElementById(list.getAttribute("aria-labelledby")))) return;
      const menu = target.closest?.('[role="menu"][id]');
      if (menu && ownedMenuTriggers().some((trigger) =>
        trigger.getAttribute("aria-controls").split(/\s+/).includes(menu.id))) return;
      if (!panel.contains(target) && !button.contains(target)) setMoreOpen(false);
    }
    owner.addEventListener("pointerdown", dismiss, true);
    owner.addEventListener("focusin", dismiss, true);
    return () => {
      owner.removeEventListener("pointerdown", dismiss, true);
      owner.removeEventListener("focusin", dismiss, true);
    };
  }, [showMore]);

  return <div className="taoffice-ribbon" data-testid={testId}>
    <style>{styles + tabStyles}</style>
    <div className="taoffice-ribbon-header">
      <div className="taoffice-ribbon-quick" role="group" aria-label={label("快速访问工具栏", "Quick Access Toolbar")} aria-describedby={`${id}-availability`}>
        <WorkspaceFileSlot fileItems={saveTestId ? [{ label: saveLabel, shortcut: command + "S", disabled: !canSave || draft.saving, onClick: onSave }] : []}
          groups={[{ label: label("编辑", "Edit"), testId: "taoffice-menu-edit", children: [
            { label: undo, shortcut: command + "Z", disabled: !draft.canUndo, onClick: draft.undo },
            { label: redo, shortcut: redoChord, disabled: !draft.canRedo, onClick: draft.redo },
            ...(editMenuItems.length ? [{ label: "", separator: true }, ...editMenuItems] : []),
          ] }, ...menuGroups, { label: label("功能区", "Ribbon"), children: [
            ...groupsByTab.map((entry) => ({ label: entry.label, checked: expanded && selected.id === entry.id,
              role: "menuitemradio", onClick: () => showTab(entry.id) })),
            { label: "", separator: true },
            { label: label("折叠功能区", "Collapse ribbon"), checked: !expanded,
              onClick: () => { setExpanded(!expanded); setMoreOpen(false); } },
          ] }]} />
        {saveTestId && <IconButton className="taoffice-ribbon-icon" label={saveLabel} hint={`${saveLabel} (${command}S)`}
          disabled={!canSave || draft.saving} aria-busy={draft.saving} aria-describedby={`${id}-state`} onClick={onSave}>
          {draft.saving ? <Loader2 size={14} aria-hidden="true" className="animate-spin" /> : <Save size={14} aria-hidden="true" />}
        </IconButton>}
        <IconButton className="taoffice-ribbon-icon" label={undo} hint={`${undo} (${command}Z)`}
          disabled={!draft.canUndo} onClick={draft.undo} data-testid={`${testId}-undo`}>
          <Undo2 size={14} aria-hidden="true" />
        </IconButton>
        <IconButton className="taoffice-ribbon-icon" label={redo} hint={`${redo} (${redoChord})`}
          disabled={!draft.canRedo} onClick={draft.redo} data-testid={`${testId}-redo`}>
          <Redo2 size={14} aria-hidden="true" />
        </IconButton>
        <span id={`${id}-availability`} className="sr-only">
          {!draft.canUndo && !draft.canRedo ? unavailable : ""}
        </span>
      </div>
      <span className="taoffice-ribbon-name" data-taomni-tooltip={name}>{name}</span>
      <span className="taoffice-ribbon-state" role="status" id={`${id}-state`} data-dirty={draft.dirty}>{status}</span>
    </div>
    <div className="taoffice-ribbon-nav">
      <SectionTabs className="taoffice-ribbon-tabs" aria-label={label("功能区", "Ribbon")}>
        {groupsByTab.map((entry) => <button key={entry.id} type="button" className="taomni-section-tab"
          {...sectionTab(entry.id === selected.id)} id={`${id}-${entry.id}`} ref={entry.id === selected.id ? activeTab : undefined}
          aria-controls={`${id}-panel-${entry.id}`} onClick={() => showTab(entry.id)}
          data-testid={`${testId}-tab-${entry.id}`}>{entry.label}</button>)}
      </SectionTabs>
      {expanded && hasMore && <Button ref={moreButton} variant="ghost" className="taoffice-ribbon-more"
        data-testid="taoffice-ribbon-more" aria-expanded={showMore} aria-controls={`${id}-more`}
        onClick={() => setMoreOpen((open) => !open)} onKeyDown={closeMoreOnEscape}>
        {label("更多", "More")} <ChevronsRight size={14} aria-hidden="true" />
      </Button>}
      <IconButton className="taoffice-ribbon-icon" aria-expanded={expanded} aria-controls={`${id}-panel-${selected.id}`}
        label={expanded ? label("折叠功能区", "Collapse ribbon") : label("展开功能区", "Expand ribbon")}
        onClick={() => { setExpanded((visible) => !visible); setMoreOpen(false); }}>
        {expanded ? <ChevronUp size={14} aria-hidden="true" /> : <ChevronDown size={14} aria-hidden="true" />}
      </IconButton>
    </div>
    {groupsByTab.map((entry) => {
      const active = entry.id === selected.id;
      const groups = [...entry.groups];
      if (entry.id === "home" && saveTestId) groups.splice(entry.fileGroupLast ? groups.length : 0, 0, {
        label: label("文件", "File"),
        content: <><Button data-testid={saveTestId} variant="ghost" disabled={!canSave} busy={draft.saving} onClick={onSave}
          aria-describedby={`${id}-state`}>{saveLabel}</Button>{copy}</>,
      });
      const renderGroup = ({ label: groupLabel, content }) => <div key={groupLabel} className="taoffice-ribbon-group"
        role="group" aria-label={groupLabel}><div>{content}</div><span aria-hidden="true">{groupLabel}</span></div>;
      return <div key={entry.id} className="taoffice-ribbon-panel" role="tabpanel"
        id={`${id}-panel-${entry.id}`} aria-labelledby={`${id}-${entry.id}`} hidden={!expanded || !active}>
        <div className="taoffice-ribbon-commands" ref={active ? activeCommands : undefined}>
          {groups.slice(0, active ? visibleGroups : groups.length).map(renderGroup)}
          {active && hasMore && <div ref={morePanel} id={`${id}-more`} role="group" aria-label={label("更多命令", "More commands")}
            className="taoffice-ribbon-overflow" data-testid="taoffice-ribbon-overflow"
            data-open={showMore} inert={!showMore} tabIndex={-1} onKeyDown={closeMoreOnEscape}>
            {groups.slice(visibleGroups).map(renderGroup)}
          </div>}
        </div>
      </div>;
    })}
  </div>;
}

export function documentHistoryShortcut(event, platform, draft) {
  const mac = platform === "macos";
  if (event.defaultPrevented || event.altKey || event.nativeEvent.isComposing || event.keyCode === 229
    || !(mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey)) return false;
  const key = event.key.toLowerCase();
  const redo = (mac && key === "z" && event.shiftKey) || (!mac && key === "y" && !event.shiftKey);
  if (!redo && (key !== "z" || event.shiftKey)) return false;
  event.preventDefault();
  event.stopPropagation();
  if (redo) draft.redo();
  else draft.undo();
  return true;
}
