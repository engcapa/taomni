import { expect, it } from "vitest";
import { checkedFiles } from "./raceFiles";

const counts = { added: 1, deleted: 1, modified: 0, modeOnly: 0, typeChanged: 0, special: 0 };

function pair(oldPath: string, newPath: string) {
  return [
    { path: oldPath, before: "old", after: null },
    { path: newPath, before: null, after: "new" },
  ];
}

it.each([
  ["src/entry.ts", "src/entry.ts/main.ts"],
  ["src/head.rs/lib.rs", "src/head.rs"],
  ["src/out.md", "src/OUT.md/note.txt"],
  ["src/v1/one.txt", "src/V1/two.txt"],
  ["source/lib.rs", "Source/readme.md"],
])("rejects ambiguous components between %s and %s regardless of receipt order", (a, b) => {
  const files = pair(a, b);
  expect(() => checkedFiles(files, counts)).toThrow("unverified");
  expect(() => checkedFiles(files.reverse(), counts)).toThrow("unverified");
});

it.each([
  ["src/case.md/one.txt", "src/case.md/two.txt"],
  ["src/case.md/one.txt", "src/case.md2/two.txt"],
  ["src/case.md/one.txt", "other/CASE.md"],
])("accepts distinct names %s and %s without changing order or spelling", (a, b) => {
  const files = pair(a, b);
  expect(checkedFiles(files, counts)).toEqual(files);
  files.reverse();
  expect(checkedFiles(files, counts)).toEqual(files);
});
