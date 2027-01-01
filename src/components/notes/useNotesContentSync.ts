import { useEffect } from "react";
import { subscribeNotesChanges } from "../../lib/notes/notesChanges";
import { useNotesContentStore } from "../../stores/notesContentStore";
import { useNotesTaskStore } from "../../stores/notesTaskStore";
import { useNotesWorkspaceViewStore } from "../../stores/notesWorkspaceViewStore";
import { useNotesStore } from "../../stores/notesStore";

let owners = 0;
let release: (() => void) | undefined;

/** One application/window subscription, released when the last notes surface leaves. */
export function useNotesContentSync(): void {
  useEffect(() => {
    owners += 1;
    if (owners === 1) {
      const refresh = (ids: string[], batch = false) => {
        const contents = useNotesContentStore.getState();
        for (const id of ids) {
          if (!batch || Object.hasOwn(contents.documents, id)) void contents.refresh(id);
          if (Object.hasOwn(useNotesTaskStore.getState().records, id)) void useNotesTaskStore.getState().load(id);
        }
        void contents.loadCatalog();
        void useNotesStore.getState().loadNotes();
        void useNotesStore.getState().loadTags();
        void useNotesStore.getState().refreshAlerts();
        if (useNotesWorkspaceViewStore.getState().initialized) void useNotesWorkspaceViewStore.getState().load();
      };
      release = subscribeNotesChanges((id) => refresh([id]), (ids) => refresh(ids, true));
      // Reconcile drafts that survived a closed pane or an application restart.
      for (const id of Object.keys(useNotesContentStore.getState().documents)) {
        void useNotesContentStore.getState().refresh(id);
      }
    }
    return () => {
      owners -= 1;
      if (owners === 0) { release?.(); release = undefined; }
    };
  }, []);
}
