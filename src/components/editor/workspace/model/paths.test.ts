import { describe, expect, it } from "vitest";
import { basename } from "./paths";

describe("workspace document titles", () => {
  it.each([
    "C:\\project\\repo-b\\same.txt",
    "\\\\server\\share\\repo-b\\same.txt",
    "C:/project/repo-b/same.txt",
    "/project/repo-b/same.txt",
    "same.txt",
  ])("uses only the final component of %s for tab actions", (path) => {
    expect(basename(path)).toBe("same.txt");
  });
});
