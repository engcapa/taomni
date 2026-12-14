import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { DocumentMapPanel } from "./DocumentMapPanel";

it("resolves the current primary pane on each click and tolerates a closed pane", () => {
  const createPane = (doc: string) => new EditorView({
    parent: document.body,
    state: EditorState.create({ doc }),
  });
  const first = createPane("alpha\nbeta");
  const replacement = createPane("shorter");
  let current: EditorView | null = first;
  const getView = vi.fn(() => current);
  const panel = render(<DocumentMapPanel content={"alpha\nbeta"} getView={getView} />);
  try {
    expect(getView).not.toHaveBeenCalled();
    const line = screen.getByText("beta", { selector: ".cursor-pointer" });
    fireEvent.click(line);
    expect(first.state.selection.main.head).toBe(6);
    expect(first.hasFocus).toBe(true);

    current = replacement;
    fireEvent.click(line);
    expect(replacement.state.selection.main.head).toBe(0);
    expect(replacement.hasFocus).toBe(true);

    current = null;
    fireEvent.click(line);
    expect(getView).toHaveBeenCalledTimes(3);
  } finally {
    panel.unmount();
    first.destroy();
    replacement.destroy();
  }
});
