import type { Checkpoint } from "./checkpoint";
import { uuid } from "./workerOperation";

const reasons = [
  "oversized", "lfs", "symlink", "submodule", "unreadable", "unrepresentable",
  "index_error", "index_remove_error", "other",
] as const;
export type SkipReason = typeof reasons[number];

// Even a syntactically valid Git path can contain names, credentials or raw
// bytes in hex. Only show standard project names in standard directories.
// Never resolve, decode, normalize or echo an unfamiliar entry.
const directories = new Set(["src", "lib", "bin", "tests", "docs", "scripts", "assets", "public", "dist"]);
const files = new Set([
  "README.md", "LICENSE", "CHANGELOG.md", "Makefile", "Dockerfile", "Cargo.toml", "Cargo.lock",
  "package.json", "package-lock.json", "pnpm-lock.yaml", "yarn.lock", "tsconfig.json", "go.mod", "go.sum",
  "requirements.txt", "pyproject.toml", "index.html", "index.css", "index.ts", "index.tsx", "index.js",
  "App.tsx", "App.jsx", "main.js", "main.ts", "main.tsx", "main.rs", "lib.rs", "mod.rs", "build.rs",
  "main.go", "main.py", "main.c", "main.cpp", "build.sh", "test.sh", "logo.png", "logo.svg", "favicon.ico",
]);

function projectPath(path: string) {
  if (path.length > 64) return false;
  const parts = path.split("/");
  const name = parts.pop();
  return !!name && files.has(name) && parts.length <= 3 && parts.every((part) => directories.has(part));
}

// Called only after the original owner and publication receipt have matched.
// A report is local display data. It never grants a checkout or supplies IPC.
export function checkpointCoverage(receipt: Checkpoint) {
  const counts = new Map<SkipReason, number>();
  const paths: { reason: SkipReason; path: string }[] = [];
  for (const entry of receipt.skippedFiles) {
    const colon = entry.indexOf(":");
    const name = colon > 0 ? entry.slice(0, colon) : "";
    const reason = reasons.find((key) => key === name) ?? "other";
    counts.set(reason, (counts.get(reason) ?? 0) + 1);
    if (reason === "other" || reason === "unrepresentable") continue;
    const path = entry.slice(colon + 1);
    if (projectPath(path)) paths.push({ reason, path });
  }
  const turn = uuid(receipt.turnId) ? receipt.turnId : undefined;
  const generatedTask = /^task-[0-9a-f]{12}4[0-9a-f]{3}[89ab][0-9a-f]{15}$/.test(receipt.threadId);
  return {
    treeOid: receipt.treeOid,
    turn,
    reference: turn && generatedTask ? receipt.refName : undefined,
    candidates: receipt.includedFiles,
    skipped: receipt.skippedFiles.length,
    groups: reasons.flatMap((reason) => {
      const count = counts.get(reason);
      return count ? [{ reason, count }] : [];
    }),
    paths,
  };
}

export type CheckpointCoverage = ReturnType<typeof checkpointCoverage>;
