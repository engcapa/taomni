import JSZip from "jszip";
import { unzipSync } from "fflate";

// Reuse compressed members of large originals. Recompressing an untouched
// metafile or JPEG can grow a document past its open limit after a text edit.
export async function updateOfficeArchive(original, before, after) {
  const methods = new Map();
  unzipSync(original, { filter(entry) {
    methods.set(entry.name, entry.compression === 0 ? "STORE" : "DEFLATE");
    return false;
  } });
  const zip = await JSZip.loadAsync(original, { createFolders: false });
  for (const name of Object.keys(before)) {
    if (!Object.hasOwn(after, name)) zip.remove(name);
  }
  for (const [name, bytes] of Object.entries(after)) {
    if (bytes === before[name]) {
      // JSZip reuses a loaded compressed member when its requested method matches.
      zip.file(name).options.compression = methods.get(name);
    } else {
      const media = bytes.length >= 1024 * 1024 && name.includes("/media/");
      zip.file(name, bytes, { createFolders: false, compression: media ? "STORE" : "DEFLATE" });
    }
  }
  return zip.generateAsync({ type: "uint8array", compression: "DEFLATE", compressionOptions: { level: 9 } });
}
