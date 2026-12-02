import { exportDocxStructuredWithPages } from "@betteroffice/docx";

let fonts;

function base64(buffer) {
  const bytes = new Uint8Array(buffer);
  const parts = [];
  // Each complete chunk must encode without base64 padding.
  const chunk = 12 * 1024;
  for (let start = 0; start < bytes.length; start += chunk) {
    parts.push(btoa(String.fromCharCode(...bytes.subarray(start, start + chunk))));
  }
  return parts.join("");
}

export async function paginateWord(input, fontBytes) {
  if (fontBytes) fonts = fontBytes.map(({ key, buffer }) => ({ key, data: base64(buffer) }));
  if (!fonts?.length) return null;
  const fallback = fonts.some(({ key }) => key === "cjk") ? ["cjk"] : [];
  const fontChains = Object.fromEntries(["calibri", "aptos", "carlito", "noto sans sc"].flatMap((family) => [
    [`${family}|0|0`, ["normal", ...fallback]], [`${family}|1|0`, ["bold", ...fallback]],
    [`${family}|0|1`, ["italic", ...fallback]], [`${family}|1|1`, ["bold-italic", ...fallback]],
  ]));
  const { structured, layout } = await exportDocxStructuredWithPages(new Uint8Array(input), {
    revisionView: "accepted", stories: ["body"], includeGeometry: true, maxBlocks: 3500, maxFragments: 10000,
  }, { fonts, fontChains, defaultChain: ["normal", ...fallback] });
  if (structured.truncated || layout.truncated || !layout.pages.length || layout.pages.length > 200) return null;
  const body = structured.stories.find((story) => story.story === "body");
  if (!body) return null;
  const sourceBlocks = body.blocks.filter((block) => block.paragraph || block.kind === "table");
  const pages = layout.pages.map(({ sectionIndex, size, parityFiller }) => ({ section: sectionIndex, size, parityFiller }));
  const blocks = [];
  const byId = new Map(sourceBlocks.map((block, index) => [block.id, index]));
  for (const item of layout.fragments) {
    if (!byId.has(item.blockId) || !["block", "table"].includes(item.slice.kind)) continue;
    const rect = item.geometry?.rects[0];
    if (!rect || item.continuedFromPrevious || item.continuedOnNext) return null;
    blocks.push({ index: byId.get(item.blockId), page: item.pageIndex, rect });
  }
  return {
    pages, blocks,
    order: sourceBlocks.map((block) => ({
      kind: block.kind === "table" ? "table" : "paragraph",
      text: block.paragraph?.inlines.map((inline) => inline.text ?? "").join("") ?? null,
    })),
  };
}
