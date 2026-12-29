import { fields, time, uuid, type OperationBinding, operationApi } from "./workerOperation";

export const projectBuild = "workspace.build_project";
export const projectTest = "workspace.test_project";
export type ProjectAction = typeof projectBuild | typeof projectTest;
export const isProject = (action: unknown): action is ProjectAction => action === projectBuild || action === projectTest;

export const projectRecipes = [
  { action: projectBuild, recipe: "python-modules", program: "/usr/bin/python3", input: "/review/source.py",
    args: ["-I", "-S", "-X", "pycache_prefix=/tmp/cache", "-m", "compileall", "-q", "-f", "-r", "8", "/review"] },
  { action: projectBuild, recipe: "rust-modules", program: "/usr/bin/rustc", input: "/review/lib.rs",
    args: ["--edition=2021", "--crate-type=lib", "--emit=metadata", "-o", "/tmp/out.rmeta", "/review/lib.rs"] },
  { action: projectBuild, recipe: "c-headers", program: "/usr/bin/gcc", input: "/review/source.c",
    args: ["-std=c17", "-c", "/review/source.c", "-o", "/tmp/out.o"] },
  { action: projectBuild, recipe: "cpp-headers", program: "/usr/bin/g++", input: "/review/source.cpp",
    args: ["-std=c++17", "-c", "/review/source.cpp", "-o", "/tmp/out.o"] },
  { action: projectTest, recipe: "python-suite", program: "/usr/bin/python3", input: "/review/test_case.py",
    args: ["-I", "-B", "-S", "-m", "unittest", "discover", "-s", "/review", "-p", "test_case.py"] },
  { action: projectTest, recipe: "node-suite", program: "/usr/bin/node", input: "/review/case.test.mjs",
    args: ["--test", "--test-concurrency=1", "/review/case.test.mjs"] },
] satisfies Array<{ action: ProjectAction; recipe: string; program: string; input: string; args: string[] }>;

const kinds: Record<string, string[]> = {
  "python-modules": ["py"], "python-suite": ["py"], "rust-modules": ["rs"], "node-suite": ["mjs"],
  "c-headers": ["h"], "cpp-headers": ["h", "hh", "hpp", "hxx"],
};

export const projectRecipeNames = {
  "python-modules": "orchestration.projectPython",
  "rust-modules": "orchestration.projectRust",
  "c-headers": "orchestration.projectC",
  "cpp-headers": "orchestration.projectCpp",
  "python-suite": "orchestration.projectUnit",
  "node-suite": "orchestration.projectNode",
};

interface Entry {
  relativePath: string;
  input: string;
  bytes: number;
  sha256: string;
}

export type Project = { files: Entry[]; sha256: string; bytes: number };
const digest = (s: string) => typeof s === "string" && /^[0-9a-f]{64}$/.test(s);
const maximum = 2 * 1024 * 1024;

export function validMembers(recipe: string, path: string, names?: string[]): names is string[] {
  const tool = projectRecipes.find((r) => r.recipe === recipe);
  if (!tool || !Array.isArray(names) || names.length < 1 || names.length > 15) return false;
  const segments = path.split("/");
  const base = segments.pop() ?? "";
  const taken = [base.toLowerCase(), tool.input.slice("/review/".length)];
  for (const name of names) {
    if (typeof name !== "string" || name.length > 160 || !name.includes(".")
      || !kinds[recipe].includes(name.slice(name.lastIndexOf(".") + 1))) return false;
    const members = name.split("/");
    if (members.length > 8 || segments.length + members.length > 16 || [...segments, name].join("/").length > 512
      || members.some((v) => (v !== "__init__.py" && !/^[a-zA-Z0-9][a-zA-Z0-9_.-]{0,79}$/.test(v))
        || v.endsWith(".") || v.includes("..")
        || ["target", "node_modules", "vendor", "secrets", "credentials", "__pycache__"].includes(v.split(".")[0].toLowerCase()))) return false;
    const key = name.toLowerCase();
    if (taken.some((v) => v === key || v.startsWith(key + "/") || key.startsWith(v + "/"))) return false;
    taken.push(key);
  }
  return true;
}

export async function manifestDigest(recipe: string, entries: Entry[]) {
  const manifest = entries.map((row) => [row.relativePath, row.input, row.bytes, row.sha256]);
  const wire = new TextEncoder().encode(JSON.stringify(["taomni.workspace.sources.v1", recipe, manifest]));
  const bytes = new Uint8Array(await crypto.subtle.digest("SHA-256", wire));
  return Array.from(bytes, (n) => n.toString(16).padStart(2, "0")).join("");
}

export async function matchesProject(target: Entry & { recipe: string; project?: Project }, names: string[]) {
  const details = target.project;
  if (!details || !fields(details, 3) || !digest(details.sha256) || !Array.isArray(details.files)
    || details.files.length !== names.length || !validMembers(target.recipe, target.relativePath, names)) return false;
  const prefix = target.relativePath.slice(0, target.relativePath.lastIndexOf("/") + 1);
  let total = target.bytes;
  for (const [index, item] of details.files.entries()) {
    if (!fields(item, 4) || item.relativePath !== prefix + names[index] || item.input !== "/review/" + names[index]
      || !Number.isInteger(item.bytes) || item.bytes < 1 || item.bytes > 524288 || !digest(item.sha256)) return false;
    total += item.bytes;
  }
  return details.bytes === total && total <= maximum
    && await manifestDigest(target.recipe, [target, ...details.files]) === details.sha256;
}

export async function startProject(binding: OperationBinding, review: string, projectDigest: string) {
  if (!uuid(review) || !digest(projectDigest)) throw new Error();
  const api = operationApi("orchestration_workspace_job");
  const reply = await api.request<{
    status: string; review: string; operationId: string; expiresAtMs: number; projectDigest: string;
  }>(binding, { type: "start", review, confirmed: true, projectDigest }, 5);
  if (reply.status !== "started" || reply.review !== review || reply.projectDigest !== projectDigest
    || !uuid(reply.operationId) || !time(reply.expiresAtMs)
    || reply.expiresAtMs > Date.now() + 90000 || reply.expiresAtMs <= Date.now()) throw new Error();
  return reply.operationId;
}
