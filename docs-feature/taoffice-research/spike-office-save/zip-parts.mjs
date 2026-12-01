/**
 * ZIP 部件读取与比较（探针共用）。
 *
 * 只依赖 Node 内置模块；按中央目录枚举条目，用 inflateRawSync 还原未压缩字节，
 * 以 SHA-256 代表部件身份。目录条目（名称以 / 结尾、长度为 0）单独标记，
 * 因为 Office 引擎保存时可能重建目录记录，而这不属于内容改动。
 */
import { inflateRawSync } from "node:zlib";
import { createHash } from "node:crypto";

export function readZipParts(buffer) {
  const buf = Buffer.from(buffer);
  let eocd = -1;
  for (let i = buf.length - 22; i >= Math.max(0, buf.length - 65558); i--) {
    if (buf.readUInt32LE(i) === 0x06054b50) {
      eocd = i;
      break;
    }
  }
  if (eocd < 0) throw new Error("EOCD not found");
  const count = buf.readUInt16LE(eocd + 10);
  let off = buf.readUInt32LE(eocd + 16);
  const parts = new Map();
  const order = [];
  for (let n = 0; n < count; n++) {
    if (buf.readUInt32LE(off) !== 0x02014b50) throw new Error(`bad central header at ${off}`);
    const method = buf.readUInt16LE(off + 10);
    const compSize = buf.readUInt32LE(off + 20);
    const nameLen = buf.readUInt16LE(off + 28);
    const extraLen = buf.readUInt16LE(off + 30);
    const commentLen = buf.readUInt16LE(off + 32);
    const localOff = buf.readUInt32LE(off + 42);
    const name = buf.subarray(off + 46, off + 46 + nameLen).toString("utf8");
    const lNameLen = buf.readUInt16LE(localOff + 26);
    const lExtraLen = buf.readUInt16LE(localOff + 28);
    const dataStart = localOff + 30 + lNameLen + lExtraLen;
    const raw = buf.subarray(dataStart, dataStart + compSize);
    const bytes = method === 8 ? inflateRawSync(raw) : raw;
    parts.set(name, {
      size: bytes.length,
      sha256: createHash("sha256").update(bytes).digest("hex"),
      bytes,
      dir: name.endsWith("/") && bytes.length === 0,
    });
    order.push(name);
    off += 46 + nameLen + extraLen + commentLen;
  }
  return { parts, order };
}

/** 比较两个包的部件集合与字节，按目录条目与文件部件分别统计。 */
export function diffParts(a, b) {
  const rows = [];
  for (const name of new Set([...a.parts.keys(), ...b.parts.keys()])) {
    const pa = a.parts.get(name);
    const pb = b.parts.get(name);
    const status = !pa ? "added" : !pb ? "removed" : pa.sha256 === pb.sha256 ? "identical" : "changed";
    rows.push({ name, status, before: pa?.size ?? null, after: pb?.size ?? null, dir: (pa ?? pb).dir });
  }
  const orderSame = a.order.length === b.order.length && a.order.every((n, i) => n === b.order[i]);
  const files = rows.filter((r) => !r.dir);
  const dirs = rows.filter((r) => r.dir);
  const tally = files.reduce((m, r) => ((m[r.status] = (m[r.status] || 0) + 1), m), {});
  const dirTally = dirs.reduce((m, r) => ((m[r.status] = (m[r.status] || 0) + 1), m), {});
  return { rows, files, dirs, orderSame, tally, dirTally };
}

/** 取某部件的 XML 首处差异，用于定位引擎改写的内容。 */
export function firstDiffXml(a, b, part) {
  const pa = a.parts.get(part);
  const pb = b.parts.get(part);
  if (!pa || !pb) return null;
  const xs = pa.bytes.toString("utf8");
  const ys = pb.bytes.toString("utf8");
  let i = 0;
  while (i < xs.length && i < ys.length && xs[i] === ys[i]) i++;
  if (i === xs.length && i === ys.length) return null;
  return {
    part,
    at: i,
    before: xs.slice(Math.max(0, i - 70), i + 130),
    after: ys.slice(Math.max(0, i - 70), i + 130),
  };
}
