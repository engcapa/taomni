import { zipSync } from "fflate";

// PNG, JPEG, audio and video are already compressed. Storing large media avoids
// deflating it on the editing thread and keeps saved packages within the same
// expansion budget as the original.
export function zipOfficeParts(parts, level = 6) {
  if (!level) return zipSync(parts, { level });
  const entries = Object.fromEntries(Object.entries(parts).map(([path, bytes]) => [
    path, bytes.length >= 1024 * 1024 && /\/media\/[^/]+\.(?:png|jpe?g|gif|webp|mp[34]|m4[av]|mov|webm)$/iu.test(path)
      ? [bytes, { level: 0 }] : bytes,
  ]));
  return zipSync(entries, { level });
}
