import { createContext, useContext } from "react";

export const WorkspaceToolbarContext = createContext<((node: HTMLSpanElement | null) => void) | null>(null);

export function WorkspaceFileSlot() {
  const attach = useContext(WorkspaceToolbarContext);
  return attach ? <span ref={attach} className="inline-flex shrink-0" /> : null;
}
