// Fixed wire order shared with Client::OnCursorChange. Native handles and CSS URLs never cross IPC.
export const pageCursors = [
  "default", "pointer", "text", "crosshair", "help",
  "wait", "progress", "grab", "grabbing", "move",
  "not-allowed", "no-drop", "copy", "alias", "cell",
  "vertical-text", "zoom-in", "zoom-out", "context-menu", "e-resize",
  "w-resize", "n-resize", "s-resize", "ne-resize", "nw-resize",
  "se-resize", "sw-resize", "ns-resize", "ew-resize", "nesw-resize",
  "nwse-resize", "col-resize", "row-resize",
] as const;

export type PageCursor = typeof pageCursors[number];
