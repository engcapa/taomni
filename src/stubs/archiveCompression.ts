import { zipSync } from "fflate";
import type { ArchiveCompressionRequest, ArchiveExtraction } from "../lib/openFile/archive";
import { loadArchive } from "./archivePreview";
import { basenameOf, vfsReadBytes, vfsRemove, vfsRename, vfsWriteBytes } from "./localVfs";

const copies = new Map<string, ArchiveExtraction>();

async function writeZipCopy(request: ArchiveCompressionRequest) {
  const entries: Record<string, Uint8Array> = Object.create(null);
  const names = new Set<string>();
  let expanded = 0;
  function add(name: string, bytes: Uint8Array) {
    const key = name.replace(/\/$/, "").toLowerCase();
    if (names.has(key)) throw new Error("Archive contains a duplicate member name.");
    names.add(key);
    expanded += bytes.byteLength;
    if (bytes.byteLength > 32 * 1024 * 1024 || expanded > 256 * 1024 * 1024 || names.size > 4096) {
      throw new Error("The archive exceeds the expanded size limit.");
    }
    entries[name] = bytes;
  }
  if (request.source) {
    const source = await loadArchive(request.source);
    for (const removed of request.removals) {
      const member = source.entries[removed.index];
      if (!member || member.name !== removed.name || member.crc !== removed.crc || member.size !== removed.size) {
        throw new Error("Archive changed. Reload before removing a member.");
      }
    }
    for (const entry of source.entries) {
      if (request.removals.some((removed) => removed.index === entry.index
        || (removed.directory && entry.name.startsWith(removed.name + "/")))) continue;
      if (entry.directory) add(entry.name + "/", new Uint8Array());
      else add(entry.name, new Uint8Array(await source.content(entry)));
    }
  }
  for (const path of request.additions) add(basenameOf(path), new Uint8Array(await vfsReadBytes(path)));
  const candidate = zipSync(entries);
  if (candidate.byteLength > 64 * 1024 * 1024) throw new Error("The archive exceeds 64 MiB.");
  const staged = `${request.destination}.taomni-${crypto.randomUUID()}.part`;
  await vfsWriteBytes(staged, candidate.slice().buffer);
  try { await vfsRename(staged, request.destination); }
  finally { await vfsRemove(staged, false).catch(() => undefined); }
  return expanded;
}

export async function invokeArchiveCompression(command: string, args: Record<string, unknown>) {
  const owner = String(args.owner ?? args.path ?? "");
  if (command === "viewer_archive_job_status") return copies.get(owner) ?? null;
  if (command !== "viewer_archive_compress_start") throw new Error("This disk operation requires the desktop app.");
  const request = args.request as ArchiveCompressionRequest;
  if (request.format !== "zip") throw new Error("Create 7z archives in the desktop app.");
  if (!/\.zip$/i.test(request.destination)) throw new Error("Save the archive with the .zip extension.");
  const bytes = await writeZipCopy(request);
  const completed: ArchiveExtraction = {
    id: crypto.randomUUID(), phase: "completed", destination: request.destination,
    member: null, bytes, totalBytes: bytes, retainedBytes: 0, canResume: false,
    error: null, output: request.destination,
  };
  copies.set(owner, completed);
  return completed;
}
