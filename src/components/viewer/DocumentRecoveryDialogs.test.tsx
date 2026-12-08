import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { DocumentDraftEntry, DocumentEditLease } from "../../lib/openFile/documentEdit";
import { DocumentRecoveryDialogs } from "./DocumentRecoveryDialogs";

afterEach(cleanup);

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

const version = {
  draftId: "draft-1",
  formatVersion: 1,
  baseDigest: "base-digest",
  baseModifiedAt: 1_700_000_000,
  revision: 2,
  updatedAt: 1_700_000_060,
  operations: 1,
  bytes: 6484,
  checksum: "0307bfb6",
};

function leaseWith(list: () => Promise<DocumentDraftEntry[]>): DocumentEditLease {
  return {
    initial: new Blob(["x"]),
    baseline: { digest: "base-digest", modifiedAt: 1_700_000_000 },
    commit: vi.fn(),
    close: vi.fn(),
    drafts: {
      id: "draft-lease",
      persist: vi.fn(),
      list,
      read: vi.fn(async () => new Blob(["x"])),
      discard: vi.fn(async () => true),
    },
  };
}

function renderDrafts(lease: DocumentEditLease) {
  return render(<DocumentRecoveryDialogs
    view="drafts"
    name="quarterly.xlsx"
    path="/quarterly.xlsx"
    lease={lease}
    returnFocus={null}
    onClose={vi.fn()}
    saveCopy={vi.fn(async () => null)}
    preserveEdits={vi.fn(async () => undefined)}
    reload={vi.fn()}
    openReadOnly={vi.fn(async () => undefined)}
    resume={vi.fn()}
  />);
}

it("moves focus to read-only preview when the draft list arrives after the fallback focus", async () => {
  const pending = deferred<DocumentDraftEntry[]>();
  renderDrafts(leaseWith(() => pending.promise));
  // While the list loads, Preview is disabled, so the modal's initial focus
  // rests on Cancel.
  expect(screen.getByTestId("document-recovery-cancel")).toHaveFocus();
  pending.resolve([{ draftId: "draft-1", version, error: null }]);
  await vi.waitFor(() => expect(screen.getByTestId("document-draft-preview")).toHaveFocus());
});

it("keeps focus on preview when the draft entries are already known at open", async () => {
  const view = render(<DocumentRecoveryDialogs
    view="drafts"
    name="quarterly.xlsx"
    path="/quarterly.xlsx"
    lease={leaseWith(async () => [])}
    entries={[{ draftId: "draft-1", version, error: null }]}
    returnFocus={null}
    onClose={vi.fn()}
    saveCopy={vi.fn(async () => null)}
    preserveEdits={vi.fn(async () => undefined)}
    reload={vi.fn()}
    openReadOnly={vi.fn(async () => undefined)}
    resume={vi.fn()}
  />);
  expect(screen.getByTestId("document-draft-preview")).toHaveFocus();
  view.unmount();
});
