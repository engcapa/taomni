interface PaintTask {
  work: () => void;
  ready: () => boolean;
  remainingPaints: number;
}

const mounts = new Set<PaintTask>();
const pending = new Set<PaintTask>();
let frame: number | null = null;
let timer: number | null = null;

function available(queue: Set<PaintTask>, task: PaintTask) {
  try {
    if (task.ready()) return true;
    task.remainingPaints = 2;
    return false;
  } catch (error) {
    queue.delete(task);
    throw error;
  }
}

function scheduleFrame() {
  if ((!mounts.size && !pending.size) || frame !== null || timer !== null) return;
  frame = window.requestAnimationFrame(() => {
    frame = null;
    // A previous pane may already have queued grammar or toolbar work. Its
    // projections must not occupy the new editor's activation and first paint.
    const queue = mounts.size ? mounts : pending;
    let next: PaintTask | undefined;
    try {
      for (const task of queue) {
        if (!available(queue, task)) continue;
        task.remainingPaints = Math.max(0, task.remainingPaints - 1);
        if (!next && task.remainingPaints === 0) next = task;
      }
      if (next) {
        const task = next;
        timer = window.setTimeout(() => {
          timer = null;
          try {
            // A new pane can arrive, or a port disappear, after the frame
            // selected this task but before the timer gets the main thread.
            if (queue === pending && mounts.size) return;
            if (queue.has(task) && available(queue, task) && queue.delete(task)) task.work();
          } finally {
            scheduleFrame();
          }
        }, 0);
      }
    } finally {
      scheduleFrame();
    }
  });
}

function enqueue(queue: Set<PaintTask>, work: () => void, ready: () => boolean) {
  const task: PaintTask = { work, ready, remainingPaints: 2 };
  queue.add(task);
  scheduleFrame();
  return () => {
    queue.delete(task);
    if (pending.size || mounts.size) return;
    if (frame !== null) window.cancelAnimationFrame(frame);
    if (timer !== null) window.clearTimeout(timer);
    frame = null;
    timer = null;
  };
}

/** First construction yields to layout and paint, then precedes optional work.
 * Multiple panes still mount in request order, at most one per frame. */
export function scheduleEditorMount(work: () => void): () => void {
  return enqueue(mounts, work, () => true);
}

/** Grammar installation, discovery and chrome stay in a single ordered queue. */
export function scheduleAfterEditorPaint(work: () => void, ready: () => boolean = () => true): () => void {
  return enqueue(pending, work, ready);
}
