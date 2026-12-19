import { getShortcutSuffixes } from "../../hooks/useModalShortcuts";
import type { SessionConfig } from "../../lib/ipc";
import { SessionEditorView } from "./editor/SessionEditorView";
import { useSessionEditorActions } from "./editor/useSessionEditorActions";
import { useSessionEditorNavigation } from "./editor/useSessionEditorNavigation";
import { useSessionEditorState } from "./editor/useSessionEditorState";

/* ------------------------------------------------------------------ */
/*  Main component                                                     */
/* ------------------------------------------------------------------ */
interface SessionEditorProps {
  session?: SessionConfig;
  defaultGroupPath?: string | null;
  /**
   * Pre-select the protocol when creating a *new* session (no `session`
   * prop). Accepts a session-type string (e.g. `"SFTP"`, `"SSH"`); falls
   * back to SSH if unrecognized. Ignored when editing an existing session.
   */
  initialProto?: string;
  onClose: () => void;
  onCreated?: import("./editor/useSessionSave").CreatedSessionHandler;
}

export function SessionEditor({ session, defaultGroupPath = null, initialProto, onClose, onCreated }: SessionEditorProps) {
  const form = useSessionEditorState({
    session,
    initialProto,
    defaultGroupPath,
  });
  const actions = useSessionEditorActions({
    form,
    session,
    onClose,
    onCreated,
    defaultGroupPath,
  });
  const cancel = () => { if (!actions.locked()) onClose(); };
  const navigation = useSessionEditorNavigation({
    form,
    actions,
    onClose: cancel,
  });

  const shortcuts = getShortcutSuffixes();

  return <SessionEditorView
    navigation={navigation}
    form={form}
    onClose={cancel}
    actions={actions}
    session={session}
    shortcuts={shortcuts}
  />;
}
