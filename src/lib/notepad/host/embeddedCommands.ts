/**
 * Command channel for Tao Notepad views embedded in Code Workspace groups.
 * The workspace (editor switch dialog, later menu routing) can run a Notepad
 * command in the exact view that owns the document instead of guessing a target.
 */
export type EmbeddedNotepadCommandExecutor = (commandId: string) => Promise<boolean> | boolean;

const executors = new Map<string, EmbeddedNotepadCommandExecutor>();

export function embeddedNotepadViewKey(workspaceInstanceId: string, groupId: string, viewId: string): string {
  return `${workspaceInstanceId}\u0000${groupId}\u0000${viewId}`;
}

export function registerEmbeddedNotepadCommands(viewKey: string, executor: EmbeddedNotepadCommandExecutor): () => void {
  executors.set(viewKey, executor);
  return () => {
    if (executors.get(viewKey) === executor) executors.delete(viewKey);
  };
}

export async function executeEmbeddedNotepadCommand(viewKey: string, commandId: string): Promise<boolean> {
  const executor = executors.get(viewKey);
  if (!executor) return false;
  return Boolean(await executor(commandId));
}

export function hasEmbeddedNotepadCommands(viewKey: string): boolean {
  return executors.has(viewKey);
}
