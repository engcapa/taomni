import type { Dispatch, SetStateAction } from "react";
import type { OpenFileViewModel } from "./editorGroupTypes";

type Owner = Pick<OpenFileViewModel, "key" | "openInstanceId">;
type DocumentValues<T> = Owner & { values: T[] };
export type DecorationsByGroup<T> = Record<string, DocumentValues<T> | undefined>;
export type SetGroupDecorations<T> = Dispatch<SetStateAction<DecorationsByGroup<T>>>;

const EMPTY: never[] = [];

/** A group can switch documents while a transition or provider reply is pending.
 * Keep only the open identity with a projection. CodeMirror maps decorations
 * through edits in that instance until the next idle result arrives. */
export function decorationsForFile<T>(
  group: DocumentValues<T> | undefined,
  file: (Owner & { loading: boolean }) | null,
): T[] {
  if (!file || file.loading || !group || group.key !== file.key || group.openInstanceId !== file.openInstanceId) {
    return EMPTY;
  }
  return group.values;
}

export function clearDecorations(groupId: string) {
  return <T>(current: DecorationsByGroup<T>): DecorationsByGroup<T> => {
    if (!current[groupId]) return current;
    const next = { ...current };
    delete next[groupId];
    return next;
  };
}

export function publishDecorations<T>(groupId: string, owner: Owner, values: T[]) {
  const { key, openInstanceId } = owner;
  return (current: DecorationsByGroup<T>): DecorationsByGroup<T> => {
    if (!values.length) return clearDecorations(groupId)(current);
    const previous = current[groupId];
    if (previous?.key === key && previous.openInstanceId === openInstanceId && previous.values === values) {
      return current;
    }
    return { ...current, [groupId]: { key, openInstanceId, values } };
  };
}

/** A reopen may have the same path, revision and text as a pending query. */
export function currentDecorationSource(file: OpenFileViewModel, current: OpenFileViewModel | undefined): boolean {
  return current?.key === file.key && !current.loading && current.openInstanceId === file.openInstanceId
    && current.documentRevision === file.documentRevision && current.text === file.text;
}
