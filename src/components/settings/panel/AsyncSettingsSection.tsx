import { Component, createRef, type ComponentPropsWithoutRef } from "react";

type Props = ComponentPropsWithoutRef<"section"> & { loading: boolean };
type Position = { panel: HTMLElement; bottom: number };

/**
 * Keep later settings in place when a loading section above the viewport
 * finishes. React takes the snapshot immediately before replacing the rows,
 * even if focus has already moved on from the search box.
 */
export class AsyncSettingsSection extends Component<Props, unknown, Position | null> {
  private readonly section = createRef<HTMLElement>();

  getSnapshotBeforeUpdate(previous: Props): Position | null {
    if (!previous.loading || this.props.loading) return null;
    const section = this.section.current;
    const panel = section?.closest<HTMLElement>('[data-testid="settings-panel"]');
    if (!section || !panel || panel.scrollTop <= 0) return null;

    const viewport = panel.getBoundingClientRect();
    const bounds = section.getBoundingClientRect();
    if (!viewport.height || !bounds.height || bounds.bottom > viewport.top) return null;
    return { panel, bottom: bounds.bottom - viewport.top };
  }

  componentDidUpdate(_previous: Props, _state: unknown, position: Position | null) {
    const section = this.section.current;
    if (!section || !position || !position.panel.contains(section)) return;
    const { panel, bottom } = position;
    const viewport = panel.getBoundingClientRect();
    const bounds = section.getBoundingClientRect();
    if (!viewport.height || !bounds.height) return;

    // Subtract any movement the engine already handled with scroll anchoring.
    // This commit owns only the layout change, never a later user scroll.
    const remaining = bounds.bottom - viewport.top - bottom;
    if (Math.abs(remaining) >= 1) panel.scrollTop += remaining;
  }

  render() {
    const { loading: _loading, ...props } = this.props;
    return <section {...props} ref={this.section} />;
  }
}
