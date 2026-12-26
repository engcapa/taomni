import { useEffect, useId, useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import { selectFolderPath } from "../../../lib/ipc";
import type { GitWorktree, WorktreeAction } from "../../../lib/gitWorktrees";
import { Button } from "../../ui/Button";

interface Props {
  repoRoot: string;
  target: GitWorktree | null;
  busy: boolean;
  branches: string[];
  submit: (action: WorktreeAction) => void;
  cancel: () => void;
}

export function WorktreeForm({ repoRoot, target, branches, busy, submit, cancel }: Props) {
  const t = useT();
  const suggestions = useId();
  const [path, setPath] = useState("");
  const [mode, setMode] = useState("new");
  const [branch, setBranch] = useState("");
  const [revision, setRevision] = useState("HEAD");
  const [existing, setExisting] = useState("");
  const [picking, setPicking] = useState(false);
  const [error, setError] = useState("");
  const directory = useRef<HTMLInputElement>(null);
  useEffect(() => { directory.current?.focus(); }, []);
  const valid = !!path.trim() && (!!target || (mode === "existing"
    ? !!existing.trim()
    : !!revision.trim() && (mode !== "new" || !!branch.trim())));

  async function browse() {
    setPicking(true);
    setError("");
    try {
      const chosen = await selectFolderPath(repoRoot);
      if (chosen) setPath(chosen);
    } catch (err) {
      setError(String(err));
    } finally {
      setPicking(false);
    }
  }

  return (
    <form className="flex flex-col gap-2 p-3 text-ui-body" data-testid="git-worktree-form"
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) {
          if (event.key === "Enter") event.preventDefault();
          return;
        }
        if (event.key === "Escape" && !busy && !picking) {
          event.preventDefault();
          event.stopPropagation();
          cancel();
        }
      }}
      onSubmit={(event) => {
        event.preventDefault();
        if (!valid || busy || picking) return;
        submit(target
          ? { kind: "move", target, destination: path.trim() }
          : { kind: "add", path: path.trim(), branch: mode === "new" ? branch.trim() : null,
            revision: mode === "existing" ? existing.trim() : revision.trim(), detached: mode === "detached" });
      }}>
      <strong>{t(target ? "worktrees.moveTo" : "worktrees.create")}</strong>
      {target && <span className="taomni-mono select-text break-all">{target.path}</span>}
      <fieldset className="flex min-w-0 flex-col gap-2" disabled={busy || picking}>
        <div className="flex min-w-0 flex-col gap-1">
          <label htmlFor={`${suggestions}-directory`}>{t("worktrees.directory")} *</label>
          <span className="flex gap-2">
            <input id={`${suggestions}-directory`} ref={directory} data-testid="git-worktree-directory" className="taomni-input taomni-mono h-7 min-w-0 flex-1"
              required value={path} onChange={event => setPath(event.target.value)} />
            <Button busy={picking} onClick={() => void browse()}>{t("worktrees.browse")}</Button>
          </span>
        </div>
        <span className="text-ui-small text-[var(--taomni-text-muted)] break-all">{t("worktrees.relative", { root: repoRoot })}</span>
        {!target && <>
          <div className="flex flex-wrap gap-2">
            {(["new", "existing", "detached"] as const).map(value => (
              <label key={value} className="inline-flex min-h-6 items-center gap-1">
                <input type="radio" name="mode" value={value} checked={mode === value} onChange={() => setMode(value)} />
                {t(value === "new" ? "worktrees.newBranch" : `worktrees.${value}`)}
              </label>
            ))}
          </div>
          {mode !== "detached" && (
            <label className="flex flex-col gap-1">
              {t("worktrees.branch")} *
              <input data-testid="git-worktree-branch" className="taomni-input taomni-mono h-7" required
                list={mode === "existing" ? suggestions : undefined}
                value={mode === "existing" ? existing : branch}
                onChange={event => (mode === "existing" ? setExisting : setBranch)(event.target.value)} />
            </label>
          )}
          {mode !== "existing" && (
            <label className="flex flex-col gap-1">
              {t("worktrees.start")} *
              <input data-testid="git-worktree-revision" className="taomni-input taomni-mono h-7" required
                list={suggestions} value={revision} onChange={event => setRevision(event.target.value)} />
            </label>
          )}
          <datalist id={suggestions}>
            {branches.map(name => <option key={name} value={name} />)}
          </datalist>
        </>}
      </fieldset>
      {error && <div role="alert" className="select-text text-ui-danger break-all">{error}</div>}
      {!valid && !target && <div className="text-ui-small">{t("worktrees.required")}</div>}
      <div className="flex flex-wrap justify-end gap-2">
        <Button disabled={busy || picking} onClick={cancel}>{t("worktrees.cancel")}</Button>
        <Button type="submit" variant="primary" data-testid="git-worktree-submit" busy={busy} disabled={!valid || picking}>
          {t(target ? "worktrees.moveTo" : "worktrees.create")}
        </Button>
      </div>
    </form>
  );
}
