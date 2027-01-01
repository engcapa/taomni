import type { ViewerDocument } from "../../lib/viewer";
import { viewerTabHost } from "../../lib/notepad/host/viewerTabHost";
import type { NotepadHostContext } from "../../lib/notepad/host/types";
import { useRecentFilesStore } from "../../stores/app/recentFiles";
import { useNotepadPreferences } from "../../stores/notepadPreferences";
import { useNotepadStore, type NotepadDocState } from "../../stores/notepadStore";
import { NotepadMenuBar } from "./NotepadMenuBar";
import { NotepadToolbar } from "./NotepadToolbar";

export interface NotepadCommandRowProps {
  docKey: string;
  docState: NotepadDocState;
  document: Pick<ViewerDocument, "dirty" | "saving" | "large">;
  effectiveReadOnly: boolean;
  hostCtx: NotepadHostContext;
  /** Embedded in a Code Workspace group: the workspace owns file commands and splitting. */
  embeddedInWorkspace: boolean;
  onCommand: (commandId: string) => void;
  onRunSavedMacro: (name: string) => void;
}

/**
 * Notepad main menu button and toolbar. Extracted from NotepadEditor so the
 * host-specific trimming for Code Workspace groups (Scheme B) lives in one place.
 */
export function NotepadCommandRow({
  docKey,
  docState,
  document,
  effectiveReadOnly,
  hostCtx,
  embeddedInWorkspace,
  onCommand,
  onRunSavedMacro,
}: NotepadCommandRowProps) {
  const prefs = useNotepadPreferences();
  const symbols = useNotepadStore((s) => s.symbols);
  const panels = useNotepadStore((s) => s.panels);
  const ui = useNotepadStore((s) => s.ui);
  const viewMode = useNotepadStore((s) => s.viewMode);
  const insertMode = useNotepadStore((s) => s.insertMode);
  const virtualSpace = useNotepadStore((s) => s.virtualSpace);
  const macro = useNotepadStore((s) => s.macro);
  const recentFiles = useRecentFilesStore((s) => s.recentFiles);
  const allSymbolsOn = Object.values(symbols).every(Boolean);

  const activeHostDoc = viewerTabHost.getActiveDoc(hostCtx);
  const menuDocuments = viewerTabHost.listOpenDocs(hostCtx).map((hostDoc) => ({
    docKey: hostDoc.docKey,
    title: hostDoc.title || hostDoc.path?.split(/[\\/]/).pop() || hostDoc.docKey,
    active: activeHostDoc?.docKey === hostDoc.docKey,
  }));
  const menuChecks: Record<string, boolean> = {
    "view.wordWrap": prefs.wrap,
    "view.showWhitespace": symbols.space,
    "view.showTab": symbols.tab,
    "view.showEol": symbols.eol,
    "view.showNonPrinting": symbols.nonprint,
    "view.indentGuide": symbols.indent,
    "view.showAllSymbols": allSymbolsOn,
    "view.toggleSplit": docState.split,
    "view.toggleSyncV": docState.syncScrollV,
    "view.toggleSyncH": docState.syncScrollH,
    "view.toggleDocMap": panels.minimap.open,
    "view.toggleDocList": panels.doclist.open,
    "view.toggleCharPanel": panels.chars.open,
    "view.toggleSearchResults": panels.results.open,
    "view.toggleLineNumbers": prefs.showLineNumbers,
    "view.toggleRuler": prefs.showRuler,
    "view.toggleMenubar": ui.menubar,
    "view.toggleToolbar": ui.toolbar,
    "view.toggleStatusbar": ui.statusbar,
    "view.fullscreen": viewMode === "fullscreen",
    "view.postIt": viewMode === "postit",
    "view.distractionFree": viewMode === "focus",
    "edit.toggleChangeHistory": prefs.showChangeHistory,
    "edit.toggleOverwrite": !insertMode,
    "edit.toggleVirtualSpace": virtualSpace,
    "file.toggleReadonly": effectiveReadOnly,
    "macro.toggleRecord": macro.recording,
  };

  return (
    <div className="np-command-row">
      {ui.menubar && (
        <NotepadMenuBar
          docKey={docKey}
          dirty={document.dirty}
          readOnly={effectiveReadOnly}
          recordingMacro={macro.recording}
          recordedSteps={macro.buffer.length}
          hasRecordedBuffer={macro.buffer.length > 0}
          recentFiles={recentFiles.map((r) => r.path)}
          savedMacros={macro.saved.map((m) => ({ name: m.name, shortcut: m.key }))}
          documents={menuDocuments}
          checks={menuChecks}
          capabilities={{ pinTabs: hostCtx.host !== "workspace" }}
          onCommand={onCommand}
          onOpenRecent={(path) => void viewerTabHost.openFile(path, hostCtx)}
          onOpenAllRecent={() => onCommand("file.openAllRecentFiles")}
          onClearRecent={() => onCommand("file.clearRecentFiles")}
          onOpenSavedMacro={onRunSavedMacro}
          onValidateMacros={() => onCommand("tools.validateMacros")}
          onActivateDocument={(targetDocKey) => viewerTabHost.activateDoc(targetDocKey, hostCtx)}
        />
      )}

      {ui.toolbar && (
        <NotepadToolbar
          docKey={docKey}
          dirty={document.dirty}
          readOnly={effectiveReadOnly}
          large={document.large}
          saving={document.saving}
          wrap={prefs.wrap}
          allSymbols={allSymbolsOn}
          split={docState.split}
          syncScroll={docState.syncScrollV || docState.syncScrollH}
          hasRecordedBuffer={macro.buffer.length > 0}
          panels={{
            minimap: panels.minimap.open,
            doclist: panels.doclist.open,
            chars: panels.chars.open,
          }}
          recordingMacro={macro.recording}
          embeddedInWorkspace={embeddedInWorkspace}
          onCommand={onCommand}
        />
      )}
    </div>
  );
}
