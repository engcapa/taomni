import { samplePreview } from "./orchestrationSampleInput";
import { sqliteOwnerFixture } from "./orchestrationSqliteReceipt";
import { handoffHistory } from "./orchestrationHandoff";
import { selectedDirectoryFixture } from "./orchestrationSelectedDirectory";
import { includeGraphFixture } from "./orchestrationIncludeGraph";
import { directoryLimitFixture } from "./orchestrationDirectoryLimit";
// Renderer examples only. The simulated worker cannot read the Notes store.
import { devProfileFixture } from "./orchestrationDevProfiles";
import { noteOwnerFixture } from "./orchestrationNoteOwner";
import { documentExample } from "./orchestrationDocument";
import { chatExample } from "./orchestrationLocalChat";
import { workspaceJobFixture } from "./orchestrationWorkspaceJob";
import { databaseFixture, remoteFixture, storageFixture } from "./orchestrationDatabase";

type Lifecycle = { generation: string; dbCancelRequested?: boolean; jobStopRequested?: boolean };
type Demo = { review?: string; expires?: number; started?: number; withdrawn?: boolean };
const sessions = new WeakMap<Lifecycle, Map<string, Demo>>();

export function workerFixture(cmd: string, args: Record<string, unknown>, state: Lifecycle) {
  switch (cmd) {
    case "orchestration_browser_session": return devProfileFixture(args, state) ?? documentExample(state, args);
    case "orchestration_local_chat": return chatExample(state, args);
    case "orchestration_workspace_job": {
      const request = args.request as { command?: { type?: string }; directoryScope?: unknown; input?: unknown };
      if (request?.command?.type === "includeGraph") return includeGraphFixture(args, state);
      if (request?.command?.type === "selectedList") return selectedDirectoryFixture(args, state);
      if (request?.directoryScope) return directoryLimitFixture(args, state);
      return request?.input ? samplePreview(args, state.generation) : workspaceJobFixture(args, state.generation, state);
    }
    case "orchestration_storage_session": return storageFixture(args, state.generation, state);
    case "orchestration_remote_session": return remoteFixture(args, state.generation);
    case "orchestration_database_session": return (args.request as { sqliteApproval?: unknown })?.sqliteApproval
      ? sqliteOwnerFixture(args, state) : handoffHistory(args, state) ?? databaseFixture(args, state.generation, state);
    case "orchestration_note_session": return (args.request as { owner?: unknown })?.owner
      ? noteOwnerFixture(args, state) : noteFixture(args, state);
  }
}

function noteFixture(args: Record<string, unknown>, state: Lifecycle) {
  const { generation, taskId, dispatchId, command } = args.request as {
    generation: string; taskId: string; dispatchId: string;
    command: { type: string; query?: string; review?: string; operationId?: string; confirmed?: boolean; acknowledgePublicNotes?: boolean };
  };
  const read = taskId === "T-142" && dispatchId === "disp-142";
  if (generation !== state.generation || new URLSearchParams(window.location.search).get("fleetFixture") !== "note-session"
    || (!read && (taskId !== "T-141" || dispatchId !== "disp-141"))) throw new Error();
  const binding = { generation, taskId, dispatchId };
  const data = sessions.get(state) ?? new Map<string, Demo>();
  sessions.set(state, data);
  const progress = data.get(taskId) ?? {};
  data.set(taskId, progress);
  const now = Date.now();
  const operationId = read ? "901f72da-471b-4f89-a4b2-e53c3a59022b" : "84f9f251-c9a5-49a5-89e6-2a3fb22c849a";
  if (command.type === "history") {
    const started = progress.started;
    return { ...binding, status: "history", items: started ? [{
      operationId, dispatchId, startedAtMs: started, updatedAtMs: now, expiresAtMs: started + 90000,
      state: progress.withdrawn ? "revoked" : now >= started + 90000 ? "expired" : "ready",
    }] : [] };
  }
  if (command.type === "cancel" && command.operationId === operationId && progress.started && !progress.withdrawn) {
    progress.withdrawn = true;
    return { ...binding, operationId, status: "revoked" };
  }
  if (command.type === "selectNotes" && command.query === (read ? "Atlas release" : "Atlas")) {
    const target = read ? { action: "notes.read", title: "Atlas release", body: "Public release checklist\nReview the example." }
      : { action: "notes.search", titles: ["Atlas preview", "Atlas release"] };
    progress.review = crypto.randomUUID();
    progress.expires = now + 60000;
    return { ...binding, status: "review", review: progress.review, expiresAtMs: progress.expires, target };
  }
  if (!progress.review || command.review !== progress.review || !progress.expires || progress.expires <= now) throw new Error();
  const review = progress.review;
  delete progress.review;
  if (command.type === "dismiss") return { ...binding, status: "dismissed", review };
  if (command.type === "start" && command.confirmed && command.acknowledgePublicNotes) {
    progress.started = now;
    progress.withdrawn = false;
    return { ...binding, status: "started", review, operationId, expiresAtMs: now + 90000 };
  }
  throw new Error();
}
