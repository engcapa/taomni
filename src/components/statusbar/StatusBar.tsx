import {
  Bot,
  Check,
  GitBranch,
  Monitor,
  Wifi,
  KeyRound,
  Eye,
  Moon,
  Sun,
  Mic,
  Search,
  Shield,
  Sparkles,
  Cpu,
  Loader2,
  X,
  Lock,
} from "lucide-react";
import { useCallback, useEffect, useRef, useState, type MouseEvent as ReactMouseEvent, type ReactNode } from "react";
import { useAppTheme } from "../../lib/appTheme";
import { writeText } from "../../lib/clipboard";
import { useAppStore } from "../../stores/appStore";
import { useWorkspacePlatformStore } from "../../stores/workspacePlatformStore";
import { activeWorkspaceRuntimeTabId } from "../../lib/workspaceRuntimeIdentity";
import { useSessionStore } from "../../stores/sessionStore";
import { useAiStore } from "../../stores/aiStore";
import {
  useCodeWorkspaceStatusStore,
  type CodeWorkspaceNavigationSegment,
  type CodeWorkspaceStatusSegments,
} from "../../stores/codeWorkspaceStatusStore";
import { useT } from "../../lib/i18n";
import { useAppThemeI18nLabel } from "../../lib/i18n/labels";
import { SocksCapRecoveryStatus } from "./SocksCapRecoveryStatus";
import { BrowserDownloadsStatus } from "./BrowserDownloadsStatus";

/**
 * Copy-with-feedback state shared by status-bar text: copies to the clipboard,
 * then briefly swaps the tooltip to "Copied to clipboard" and appends a check
 * mark. Right-click copy follows the PathBreadcrumb convention for text that
 * has a primary click action.
 */
function useCopyFeedback() {
  const t = useT();
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<number | null>(null);
  useEffect(() => () => {
    if (timerRef.current !== null) window.clearTimeout(timerRef.current);
  }, []);
  const copy = useCallback(async (text: string) => {
    if (!text) return;
    try {
      await writeText(text);
      setCopied(true);
      if (timerRef.current !== null) window.clearTimeout(timerRef.current);
      timerRef.current = window.setTimeout(() => setCopied(false), 1200);
    } catch {
      // Clipboard unavailable — the tooltip still shows the full value.
    }
  }, [t]);
  return { copied, copiedTitle: t("common.copied"), copy };
}

/**
 * Text that truncates with an ellipsis when space runs out: hovering shows the
 * full value in a native tooltip and clicking copies it to the clipboard, so
 * status-bar info stays reachable at any font size / window width.
 */
function CopyableText({
  text,
  title,
  className = "",
  testId,
  children,
}: {
  /** Value copied to the clipboard on click. */
  text: string;
  /** Tooltip text; defaults to the rendered children (or `text`). */
  title?: string;
  className?: string;
  testId?: string;
  children?: ReactNode;
}) {
  const { copied, copiedTitle, copy } = useCopyFeedback();
  const rendered = children ?? text;
  return (
    <span
      data-testid={testId}
      className={`${className}${text ? " cursor-pointer" : ""}`}
      title={copied ? copiedTitle : (title ?? (typeof rendered === "string" ? rendered : text))}
      onClick={() => copy(text)}
    >
      {rendered}
      {copied && text && <Check className="w-3 h-3 shrink-0 text-ui-success" />}
    </span>
  );
}

/** IDEA caret widget: `line:col`, plus `(N chars[, M line breaks])` for a selection. */
export function formatWorkspaceCursor(status: Pick<CodeWorkspaceStatusSegments, "line" | "column" | "selectionChars" | "selectionLineBreaks">): string {
  const base = `${status.line}:${status.column}`;
  const chars = status.selectionChars ?? 0;
  if (chars <= 0) return base;
  const breaks = status.selectionLineBreaks ?? 0;
  const breakText = breaks > 0 ? `, ${breaks} line break${breaks === 1 ? "" : "s"}` : "";
  return `${base} (${chars} char${chars === 1 ? "" : "s"}${breakText})`;
}

/** IDEA indent widget wording: `4 spaces` / `Tab`; the source stays in the tooltip. */
export function ideaIndentationLabel(label: string): string {
  const spaces = /^Spaces:\s*(\d+)/i.exec(label);
  if (spaces) return `${spaces[1]} spaces`;
  if (/^Tabs?\b/i.test(label)) return "Tab";
  return label;
}

const SYMBOL_KIND_BADGE: Record<number, string> = {
  5: "C", 6: "m", 7: "p", 8: "f", 9: "m", 10: "E", 11: "I", 12: "ƒ", 13: "v", 14: "c", 22: "e", 23: "S",
};

function WorkspaceNavigationBar({ segments }: { segments: readonly CodeWorkspaceNavigationSegment[] }) {
  return (
    <nav
      aria-label="Navigation bar"
      data-testid="status-bar-workspace-navbar"
      className="flex min-w-0 items-center gap-1 overflow-hidden text-[var(--taomni-status-text)]"
    >
      {segments.map((segment, index) => (
        <span key={`${index}-${segment.label}`} className="flex min-w-0 shrink items-center gap-1">
          {index > 0 && <span aria-hidden="true" className="opacity-50">›</span>}
          <span
            data-testid="status-bar-workspace-navbar-segment"
            data-kind={segment.kind}
            className="flex min-w-0 items-center gap-0.5 truncate"
            title={segment.label}
          >
            {segment.kind === "symbol" && segment.symbolKind !== undefined && SYMBOL_KIND_BADGE[segment.symbolKind] && (
              <span className="shrink-0 rounded-full border border-current px-0.5 text-ui-caption leading-3 opacity-70">
                {SYMBOL_KIND_BADGE[segment.symbolKind]}
              </span>
            )}
            <span className="truncate">{segment.label}</span>
          </span>
        </span>
      ))}
    </nav>
  );
}

function StatusSegment({
  testId,
  title,
  onClick,
  copyText,
  children,
}: {
  testId?: string;
  title?: string;
  onClick?: () => void;
  /** Full value copied to the clipboard on right-click (e.g. a truncated name). */
  copyText?: string;
  children: ReactNode;
}) {
  const { copied, copiedTitle, copy } = useCopyFeedback();
  const onContextMenu = copyText
    ? (e: ReactMouseEvent) => {
        e.preventDefault();
        copy(copyText);
      }
    : undefined;
  // Primary status text (not muted/slate) so language/LSP labels like "Java"
  // stay readable on the light status bar background. Font size is inherited
  // from .taomni-status so segments scale with the app UI font size.
  const className = "flex shrink-0 items-center gap-1 font-medium max-w-[220px] truncate text-[var(--taomni-status-text)]"
    + (onClick ? " rounded px-1 hover:bg-[var(--taomni-hover)] cursor-pointer" : "");
  const common = {
    "data-testid": testId,
    title: copied ? copiedTitle : title,
    className,
    onContextMenu,
  };
  if (onClick) {
    return (
      <button type="button" {...common} onClick={onClick}>
        {children}
        {copied && <Check className="w-3 h-3 shrink-0 text-ui-success" />}
      </button>
    );
  }
  return (
    <span {...common}>
      {children}
      {copied && <Check className="w-3 h-3 shrink-0 text-ui-success" />}
    </span>
  );
}

export function StatusBar() {
  // Per-field selectors: subscribing to the whole store re-rendered the status
  // bar on every unrelated app-store mutation, and LSP progress writes
  // `statusMessage` often enough for that to matter while typing.
  const tabs = useAppStore((s) => s.tabs);
  const activeTabId = useAppStore((s) => s.activeTabId);
  const activeSideTab = useAppStore((s) => s.activeSideTab);
  const platformRuntimeTabId = useWorkspacePlatformStore((s) => activeWorkspaceRuntimeTabId(s.getWorkspace()));
  const xServerEnabled = useAppStore((s) => s.xServerEnabled);
  const xServerStatus = useAppStore((s) => s.xServerStatus);
  const statusMessage = useAppStore((s) => s.statusMessage);
  const sessions = useSessionStore((s) => s.sessions);
  const selectedSessionId = useSessionStore((s) => s.selectedSessionId);
  const workspaceStatus = useCodeWorkspaceStatusStore((s) => s.status);
  const workspaceActions = useCodeWorkspaceStatusStore((s) => s.actions);
  const setWorkspaceWidgetHost = useCodeWorkspaceStatusStore((s) => s.setWidgetHost);
  const setNavigationHost = useCodeWorkspaceStatusStore((s) => s.setNavigationHost);
  const navigationPortalOwner = useCodeWorkspaceStatusStore((s) => s.navigationPortalOwner);
  const { mode, resolvedTheme } = useAppTheme();
  const [online, setOnline] = useState(navigator.onLine);
  const activeTab = tabs.find((tab) => tab.id === activeTabId);
  const selected = sessions.find((session) => session.id === selectedSessionId);
  const aiConfig = useAiStore((s) => s.config);
  const activeProvider = aiConfig?.llm.active ?? "—";
  const activeAsr = aiConfig?.asr.active ?? "—";
  const fullLocal = !!aiConfig?.full_local_mode;
  const fullyDisabled = !!aiConfig?.fully_disabled;
  const ccEnabled = !!aiConfig?.cc_bridge.enabled;
  const codexEnabled = !!aiConfig?.codex_bridge.enabled;
  const searchEnabled = !!aiConfig?.web_search.client_enabled;
  const t = useT();
  const themeLabel = useAppThemeI18nLabel();
  const showWorkspaceSegments = !!workspaceStatus && (activeSideTab === "workspaces"
    ? workspaceStatus.tabId === platformRuntimeTabId
    : activeSideTab === "sessions" && activeTab?.type === "code-workspace"
      && workspaceStatus.tabId === activeTabId);

  useEffect(() => {
    const update = () => setOnline(navigator.onLine);
    window.addEventListener("online", update);
    window.addEventListener("offline", update);
    return () => {
      window.removeEventListener("online", update);
      window.removeEventListener("offline", update);
    };
  }, []);

  const dot = (cls: string) => (
    <span className={`w-1.5 h-1.5 rounded-full ${cls}`} />
  );

  return (
    <div data-testid="status-bar" className="taomni-status min-h-6 flex items-center px-2 gap-3">
      <SocksCapRecoveryStatus />
      <BrowserDownloadsStatus />
      {/* ED-PARITY-010 DEC-010-06: a focused code workspace owns the status
          bar like IDEA — navigation bar left, editor widgets right. */}
      {showWorkspaceSegments && workspaceStatus ? (
        <div
          ref={setNavigationHost}
          data-testid="status-bar-workspace-navbar-host"
          className="flex h-full min-w-0 flex-1 items-center overflow-hidden"
        >
          {/* ED-PARITY-011: the active editor portals its interactive
              breadcrumbs here; the read-only path is the fallback. */}
          {!navigationPortalOwner && <WorkspaceNavigationBar segments={workspaceStatus.navigation ?? []} />}
        </div>
      ) : (
        <>
      <span className="flex items-center gap-1 min-w-0">
        <Eye className="w-3 h-3 shrink-0" />
        <span className="shrink-0">{t("statusBar.sessions", { count: sessions.length })}</span>
        <span className="shrink-0">•</span>
        {selected ? (
          <CopyableText text={selected.name} className="truncate min-w-0" testId="status-bar-selected-session">
            {selected.name}
          </CopyableText>
        ) : (
          <span className="truncate min-w-0">{t("statusBar.none")}</span>
        )}
      </span>
      <span className="taomni-divider-v h-3" />
      <span className="flex items-center gap-1 min-w-0" title={online ? t("statusBar.networkOnline") : t("statusBar.networkOffline")}>
        <Wifi className={`w-3 h-3 shrink-0 ${online ? "text-ui-success" : "text-ui-danger"}`} />
        <span className="truncate min-w-0">{online ? t("statusBar.networkOnline") : t("statusBar.networkOffline")}</span>
      </span>
      <span className="flex items-center gap-1 min-w-0" title={xServerStatus?.provider ? `${xServerStatus.provider} · ${xServerStatus.endpoint}` : undefined}>
        <Monitor className={`w-3 h-3 shrink-0 ${xServerEnabled ? "text-ui-success" : "text-[var(--taomni-text-muted)]"}`} />
        <span className="shrink-0">X11:</span>
        {xServerEnabled ? (
          <CopyableText text={xServerStatus?.display || xServerStatus?.endpoint || ""} className="truncate min-w-0" />
        ) : (
          <span className="truncate min-w-0">{t("statusBar.x11Off")}</span>
        )}
      </span>
      <span className="flex items-center gap-1 min-w-0" title={t("statusBar.auth")}>
        <KeyRound className="w-3 h-3 shrink-0 text-[var(--taomni-text-muted)]" />
        <span className="truncate min-w-0">{t("statusBar.auth")}</span>
      </span>

      {!fullyDisabled && (
        <>
          <span className="taomni-divider-v h-3" />

          {/* ASR segment */}
          <span
            className="flex items-center gap-1 min-w-0"
            title={t("statusBar.asrTooltip", { provider: activeAsr })}
          >
            <Mic className="w-3 h-3 shrink-0" />
            {dot(aiConfig ? "bg-[var(--taomni-success-icon)]" : "bg-[var(--taomni-text-muted)]")}
            <span className="hidden xl:inline truncate min-w-0">ASR</span>
          </span>

          {/* LLM segment */}
          <span
            className="flex items-center gap-1 min-w-0"
            title={t("statusBar.llmTooltip", { provider: activeProvider })}
          >
            <Bot className="w-3 h-3 shrink-0" />
            {dot(aiConfig ? "bg-[var(--taomni-success-icon)]" : "bg-[var(--taomni-text-muted)]")}
            <CopyableText
              text={aiConfig ? activeProvider : ""}
              title={t("statusBar.llmTooltip", { provider: activeProvider })}
              className="truncate min-w-0"
            >
              {t("statusBar.llm", { provider: activeProvider })}
            </CopyableText>
          </span>

          {/* Web search segment */}
          <span
            className="flex items-center gap-1 min-w-0"
            title={t("statusBar.webSearchTooltip", {
              state: searchEnabled ? t("common.enabled") : t("common.disabled"),
              provider: aiConfig?.web_search.client_provider ?? "—",
            })}
          >
            <Search className="w-3 h-3 shrink-0" />
            {dot(searchEnabled ? "bg-[var(--taomni-success-icon)]" : "bg-[var(--taomni-text-muted)]")}
          </span>

          {/* Claude Code segment */}
          {ccEnabled && (
            <span
              className="flex items-center gap-1 min-w-0"
              title={t("statusBar.claudeCodeTooltip")}
            >
              <Cpu className="w-3 h-3 shrink-0" />
              {dot("bg-[var(--taomni-success-icon)]")}
              <span className="truncate min-w-0">CC</span>
            </span>
          )}

          {codexEnabled && (
            <span
              className="flex items-center gap-1 min-w-0"
              title="Codex app-server enabled"
            >
              <Cpu className="w-3 h-3 shrink-0" />
              {dot("bg-[var(--taomni-success-icon)]")}
              <span className="truncate min-w-0">Codex</span>
            </span>
          )}

          {/* Privacy segment */}
          {fullLocal && (
            <span
              className="flex items-center gap-1 min-w-0 text-ui-info"
              title={t("statusBar.fullLocalTooltip")}
            >
              <Shield className="w-3 h-3 shrink-0" />
              <span className="truncate min-w-0">{t("statusBar.fullLocalShort")}</span>
            </span>
          )}
        </>
      )}

      {fullyDisabled && (
        <>
          <span className="taomni-divider-v h-3" />
          <span
            className="flex items-center gap-1 min-w-0 text-ui-warning"
            title={t("statusBar.aiOffTooltip")}
          >
            <Sparkles className="w-3 h-3 shrink-0" />
            <span className="truncate min-w-0">{t("statusBar.aiOff")}</span>
          </span>
        </>
      )}

        </>
      )}
      <div className="flex-1" />
      {statusMessage && (
        <CopyableText text={statusMessage} className="truncate max-w-[260px]" testId="status-bar-message" />
      )}

      {showWorkspaceSegments && workspaceStatus?.lspProgress && (
        <span
          data-testid="status-bar-workspace-lsp-progress"
          className="flex min-w-0 max-w-[300px] items-center gap-1 text-[var(--taomni-status-text)]"
          title={`${workspaceStatus.lspProgress.label}${workspaceStatus.lspProgress.message
            ? ` · ${workspaceStatus.lspProgress.message}`
            : ""}${workspaceStatus.lspProgress.cancellable ? " · cancel" : ""}`}
        >
          <Loader2 className="w-3 h-3 shrink-0 animate-spin" />
          <span className="truncate">{workspaceStatus.lspProgress.label}</span>
          {workspaceStatus.lspProgress.percentage !== null && (
            <span className="taomni-mono shrink-0 text-ui-caption">
              {workspaceStatus.lspProgress.percentage}%
            </span>
          )}
          {workspaceStatus.lspProgress.cancellable && workspaceActions?.cancelLspProgress && (
            <button
              type="button"
              aria-label="Cancel language server task"
              title="Cancel language server task"
              className="shrink-0 rounded p-0.5 hover:bg-[var(--taomni-hover)]"
              onClick={workspaceActions.cancelLspProgress}
            >
              <X className="w-3 h-3" />
            </button>
          )}
        </span>
      )}

      {showWorkspaceSegments && workspaceStatus && (
        <>
          <span
            ref={setWorkspaceWidgetHost}
            data-testid="status-bar-workspace-widgets"
            className="flex shrink-0 items-center gap-2 empty:hidden"
          />
          <span className="taomni-divider-v h-3" />
          {workspaceStatus.cursorAvailable !== false && (
          <StatusSegment
            testId="status-bar-workspace-cursor"
            title={`Cursor · line ${workspaceStatus.line}, column ${workspaceStatus.column}`}
          >
            <span className="taomni-mono">{formatWorkspaceCursor(workspaceStatus)}</span>
          </StatusSegment>
          )}
          {workspaceStatus.codeWidgets !== false && (
          <StatusSegment
            testId="status-bar-workspace-indentation"
            title="Indentation · click to cycle Spaces (2), Spaces (4), and Tab (4)"
            onClick={workspaceActions?.cycleIndentation}
          >
            {ideaIndentationLabel(workspaceStatus.indentation ?? "Spaces: 2")}
          </StatusSegment>
          )}
          {workspaceStatus.readOnly && (
            <StatusSegment testId="status-bar-workspace-readonly" title="File is read-only">
              <Lock className="h-3 w-3 shrink-0" aria-label="Read-only" />
            </StatusSegment>
          )}
          {workspaceStatus.cursorAvailable !== false && (<>
          <StatusSegment
            testId="status-bar-workspace-encoding"
            title={`${workspaceStatus.encoding} · open file encoding options`}
            onClick={workspaceActions?.chooseEncoding ?? workspaceActions?.toggleBom}
          >
            {workspaceStatus.encoding}
          </StatusSegment>
          <StatusSegment
            testId="status-bar-workspace-eol"
            title="Line endings · click to cycle LF, CRLF, and CR"
            onClick={workspaceActions?.cycleEol}
          >
            {workspaceStatus.eol}
          </StatusSegment>
          </>)}
          <StatusSegment
            testId="status-bar-workspace-language"
            title={workspaceStatus.languageId
              ? `Language: ${workspaceStatus.languageId} · open Language Servers settings`
              : "Language unknown · open Language Servers settings"}
            onClick={workspaceActions?.openLanguagePanel}
          >
            <span className="rounded border border-[var(--taomni-divider)] bg-[var(--taomni-card-bg)] px-1.5 py-px text-[var(--taomni-text)]">
              {workspaceStatus.languageId ?? "Plain Text"}
            </span>
          </StatusSegment>
          {workspaceStatus.dirty && (
            <StatusSegment testId="status-bar-workspace-dirty" title={t("statusBar.unsaved")}>
              {t("statusBar.unsaved")}
            </StatusSegment>
          )}
          {workspaceStatus.codeWidgets !== false && (
          <StatusSegment
            testId="status-bar-workspace-lsp"
            title={`${workspaceStatus.lspLabel ?? (workspaceStatus.lspActive ? "LSP active" : "No language server")} · open Language Servers settings`}
            onClick={workspaceActions?.openLanguagePanel}
            copyText={workspaceStatus.lspLabel ?? ""}
          >
            {dot(workspaceStatus.lspError
              ? "bg-[var(--taomni-warning-icon)]"
              : workspaceStatus.lspActive
                ? "bg-[var(--taomni-success-icon)]"
                : "bg-[var(--taomni-text-muted)]")}
            <span className="truncate text-[var(--taomni-text)]">
              {workspaceStatus.lspLabel ?? (workspaceStatus.lspActive ? "LSP" : "No LSP")}
            </span>
          </StatusSegment>
          )}
          {workspaceStatus.gitBranch && (
            <StatusSegment
              testId="status-bar-workspace-git"
              title={`Git branch ${workspaceStatus.gitBranch}${workspaceStatus.gitAhead || workspaceStatus.gitBehind
                ? ` · ahead ${workspaceStatus.gitAhead} · behind ${workspaceStatus.gitBehind}`
                : ""}`}
              onClick={workspaceActions?.openGitManager}
              copyText={workspaceStatus.gitBranch}
            >
              <GitBranch className="w-3 h-3 shrink-0" />
              <span className="truncate">{workspaceStatus.gitBranch}</span>
              {(workspaceStatus.gitAhead > 0 || workspaceStatus.gitBehind > 0) && (
                <span className="taomni-mono shrink-0 text-ui-caption opacity-80">
                  {workspaceStatus.gitAhead > 0 ? `↑${workspaceStatus.gitAhead}` : ""}
                  {workspaceStatus.gitBehind > 0 ? `↓${workspaceStatus.gitBehind}` : ""}
                </span>
              )}
            </StatusSegment>
          )}
          {workspaceStatus.largeFile && (
            <StatusSegment
              testId="status-bar-workspace-large-file"
              title="Large file mode: semantic highlighting, inlay hints and usage highlight are off for performance. Syntax highlighting and on-demand features (completion, hover, go-to) still work."
            >
              {t("statusBar.largeFileMode")}
            </StatusSegment>
          )}
          <StatusSegment
            testId="status-bar-workspace-zoom"
            title="Editor font size"
          >
            {workspaceStatus.fontSize}px
          </StatusSegment>
        </>
      )}

      {!showWorkspaceSegments && (
        <>
      <span className="taomni-divider-v h-3 shrink-0" />
      <span
        className="flex items-center gap-1 min-w-0"
        title={t("statusBar.themeLabel", { mode: themeLabel(mode) })}
      >
        {resolvedTheme === "dark" ? <Moon className="w-3 h-3 shrink-0" /> : <Sun className="w-3 h-3 shrink-0" />}
        <span className="truncate min-w-0">{t("statusBar.themeLabel", { mode: themeLabel(mode) })}</span>
      </span>
      <span className="taomni-divider-v h-3 shrink-0" />
      <span
        className="taomni-mono min-w-0 truncate"
        title={`${activeTab?.type ?? t("statusBar.activeTabNone")} • ${t("statusBar.terminalsCount", { count: tabs.filter((tab) => tab.type === "terminal").length })}`}
      >
        {activeTab?.type ?? t("statusBar.activeTabNone")} • {t("statusBar.terminalsCount", { count: tabs.filter((tab) => tab.type === "terminal").length })}
      </span>
      <span className="taomni-divider-v h-3 shrink-0" />
      <span className="min-w-0 truncate" title={t("statusBar.versionTag", { version: "0.2.0" })}>
        {t("statusBar.versionTag", { version: "0.2.0" })}
      </span>
        </>
      )}
    </div>
  );
}
