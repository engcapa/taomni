import { unzipSync } from "fflate";

const COPY_ONLY_PARTS = /^(docmetadata\/|_xmlsignatures\/|xl\/(?:tables|pivottables)\/|xl\/media\/.*\.svg$)/u;
const VBA_PART = /^xl\/vbaproject(?:signature[^/]*)?\.bin$/u;

// Keep package parts with known round-trip gaps at the original path. Reading
// the directory via a filter avoids decompressing worksheet and media data.
export function workbookNeedsCopy(bytes) {
  let requiresCopy = false;
  try {
    unzipSync(bytes, { filter: ({ name }) => {
      const part = name.toLowerCase();
      requiresCopy ||= COPY_ONLY_PARTS.test(part) || VBA_PART.test(part);
      return false;
    } });
  } catch {
    // An encrypted or uninspectable package must retain its original bytes.
    return true;
  }
  return requiresCopy;
}
