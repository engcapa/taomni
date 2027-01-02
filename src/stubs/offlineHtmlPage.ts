/**
 * VFS renderer for opaque HTML frames. Embed only the declared local
 * resources. A temporary entry has no directory authority, even for CSS.
 * Native authorization and transport are verified separately.
 */
import { vfsReadBytes, parentOf } from "./localVfs";

const MAX_RESOURCE_BYTES = 8 * 1024 * 1024;
const MAX_TOTAL_BYTES = 24 * 1024 * 1024;
const MAX_RESOURCES = 128;
const MAX_CSS_DEPTH = 8;
const resourceTypes: Record<string, string> = {
  css: "text/css", js: "application/javascript", mjs: "application/javascript",
  png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp",
  svg: "image/svg+xml", avif: "image/avif", bmp: "image/bmp", ico: "image/x-icon",
  woff: "font/woff", woff2: "font/woff2", ttf: "font/ttf", otf: "font/otf",
};

function resourcePath(root: string | null, source: string, base: string | null): string | null {
  if (root === null || base === null) return null;
  const value = source.trim();
  if (!value || /^(?:[a-z][\w+.-]*:|\/\/|#)/i.test(value)) return null;
  let decoded: string;
  try { decoded = decodeURIComponent(value.split(/[?#]/)[0]); } catch { return null; }
  if (/[\\\u0000-\u001f]/.test(decoded) || decoded.startsWith("/")) return null;
  const segments = base.split("/").filter(Boolean);
  const floor = root.split("/").filter(Boolean).length;
  for (const segment of decoded.split("/")) {
    if (segment === "..") { if (segments.length <= floor) return null; segments.pop(); }
    else if (segment && segment !== ".") segments.push(segment);
  }
  const path = `/${segments.join("/")}`;
  return path.startsWith(`${root}/`) ? path : null;
}

function dataUri(bytes: Uint8Array, type: string): string {
  let binary = "";
  for (let start = 0; start < bytes.length; start += 0x8000) binary += String.fromCharCode(...bytes.subarray(start, start + 0x8000));
  return `data:${type};base64,${btoa(binary)}`;
}

async function replaceAsync(source: string, pattern: RegExp, replace: (match: RegExpMatchArray) => Promise<string>): Promise<string> {
  const matches = [...source.matchAll(pattern)];
  let output = "";
  let end = 0;
  for (const match of matches) {
    output += source.slice(end, match.index) + await replace(match);
    end = match.index! + match[0].length;
  }
  return output + source.slice(end);
}

/** Embed only known VFS resources. Standard web URLs stay external and
 * are fetched by the isolated frame under its own content policy. */
export function createHtmlResourceLoader(root: string | null, network = false) {
  let total = 0;
  let count = 0;
  const cache = new Map<string, Uint8Array>();
  const generated = new Set<string>();
  const read = async (path: string): Promise<Uint8Array> => {
    const cached = cache.get(path);
    if (cached) return cached;
    if (++count > MAX_RESOURCES) throw new Error("too_large: Too many HTML resources");
    const bytes = new Uint8Array(await vfsReadBytes(path));
    total += bytes.length;
    if (bytes.length > MAX_RESOURCE_BYTES || total > MAX_TOTAL_BYTES) throw new Error("too_large: HTML resources exceed the browser preview limit");
    cache.set(path, bytes);
    return bytes;
  };
  const rewriteCss = async (source: string, base = root, ancestors = new Set<string>()): Promise<string> => {
    // Escaped CSS URLs need a full CSS parser. Fail these declarations closed
    // rather than leave a relative URL pointing at the top-level blob origin.
    if (source.includes("\\")) return "";
    const css = source.replace(/\/\*[\s\S]*?\*\//g, "");
    const imported = await replaceAsync(css, /@import\s+(?:url\(\s*(?:"([^"]*)"|'([^']*)'|([^\s)'";]+))\s*\)|"([^"]*)"|'([^']*)')\s*([^;]*);/gi, async (match) => {
      const href = match[1] ?? match[2] ?? match[3] ?? match[4] ?? match[5];
      if (network && /^https?:\/\//i.test(href)) return match[0];
      const target = resourcePath(root, href, base);
      const media = match[6].trim();
      if (!target || resourceTypes[target.split(".").pop()?.toLowerCase() ?? ""] !== "text/css" ||
        ancestors.has(target) || ancestors.size >= MAX_CSS_DEPTH || /[{}@]/.test(media)) return "";
      try {
        const rewritten = await rewriteCss(new TextDecoder().decode(await read(target)), parentOf(target), new Set([...ancestors, target]));
        return media ? `@media ${media}{${rewritten}}` : rewritten;
      } catch { return ""; }
    });
    return replaceAsync(network ? imported : imported.replace(/@import[^;]*(?:;|$)/gi, ""), /url\(\s*(?:"([^"]*)"|'([^']*)'|([^\s)'";]+))\s*\)/gi, async (match) => {
      const href = match[1] ?? match[2] ?? match[3];
      if (/^#[\w:.-]+$/.test(href) || generated.has(href)) return `url("${href}")`;
      const resource = await asset(href, base, ancestors);
      return `url("${resource ?? "data:,"}")`;
    });
  };
  const asset = async (href: string, base = root, ancestors = new Set<string>()): Promise<string | null> => {
    if (network && /^https?:\/\//i.test(href)) return href;
    const target = resourcePath(root, href, base);
    const type = target && resourceTypes[target.split(".").pop()?.toLowerCase() ?? ""];
    // Scripts are inlined separately with a nonce, never admitted via data: CSP.
    if (!target || !type || type === "application/javascript" || ancestors.has(target)) return null;
    try {
      let bytes = await read(target);
      if (type === "text/css") bytes = new TextEncoder().encode(await rewriteCss(new TextDecoder().decode(bytes), parentOf(target), new Set([...ancestors, target])));
      const uri = dataUri(bytes, type);
      generated.add(uri);
      return uri;
    } catch { return null; }
  };
  return {
    asset,
    rewriteCss,
    script: async (href: string): Promise<string | null> => {
      const target = resourcePath(root, href, root);
      if (!target || resourceTypes[target.split(".").pop()?.toLowerCase() ?? ""] !== "application/javascript") return null;
      try { return new TextDecoder().decode(await read(target)); } catch { return null; }
    },
  };
}

const bridgeScript = (token: string) => `(()=>{const token = ${JSON.stringify(token)};const send=(kind,data={})=>parent.postMessage({type:'taomni-html-preview',token,kind,...data},'*');for(const level of ['log','warn','error','info']){const original=console[level];console[level]=(...args)=>{send('console',{level,message:args.map(String).join(' ').slice(0,16384)});original.apply(console,args)}}addEventListener('error',event=>send('console',{level:'error',message:String(event.message||'Resource failed to load')}));addEventListener('securitypolicyviolation',event=>send('blocked',{message:'Blocked '+event.effectiveDirective,href:String(event.blockedURI).slice(0,4096)}));document.addEventListener('click',event=>{const anchor=event.target.closest?.('a[href],area[href]');if(!anchor)return;event.preventDefault();event.stopImmediatePropagation();const href=anchor.getAttribute('href');if(!href)return;if(/^https?:/i.test(href))send('external',{href});else send('navigate',{href})},true);addEventListener('submit',event=>{event.preventDefault();event.stopImmediatePropagation();send('blocked',{message:'Forms are disabled in the preview'})},true);send('console',{level:'info',message:'Local sandbox ready'})})()`;

export async function createOfflineHtmlPage(
  bytes: Uint8Array,
  root: string | null,
  allowScripts: boolean,
  allowNetwork = false,
): Promise<{ url: string; token: string }> {
  const token = crypto.randomUUID();
  const nonce = crypto.randomUUID().replace(/-/g, "");
  const dom = new DOMParser().parseFromString(new TextDecoder().decode(bytes), "text/html");
  dom.querySelectorAll("base,meta[http-equiv='refresh' i],meta[http-equiv='content-security-policy' i],iframe,object,embed").forEach((node) => node.remove());
  const resources = createHtmlResourceLoader(root, allowNetwork);
  for (const element of dom.querySelectorAll("script")) {
    const source = element.getAttribute("src");
    if (!allowScripts) { element.remove(); continue; }
    if (source !== null && allowNetwork && /^https?:\/\//i.test(source)) continue;
    if (source !== null) {
      const code = await resources.script(source);
      if (code === null) { element.remove(); continue; }
      element.removeAttribute("src");
      element.removeAttribute("integrity");
      element.removeAttribute("crossorigin");
      // Parsed inline text keeps execution in the opaque child; escaping a
      // closing tag prevents a local JS string from altering the serialized DOM.
      element.textContent = code.replace(/<\/script/gi, "<\\/script");
    }
    element.setAttribute("nonce", nonce);
  }
  for (const element of dom.querySelectorAll("style")) element.textContent = await resources.rewriteCss(element.textContent ?? "");
  for (const element of dom.querySelectorAll("*")) {
    for (const attribute of Array.from(element.attributes)) {
      if (!allowScripts && /^on/i.test(attribute.name)) element.removeAttributeNode(attribute);
    }
    if (element.hasAttribute("style")) element.setAttribute("style", await resources.rewriteCss(element.getAttribute("style")!));
    if (element.tagName === "A" || element.tagName === "SCRIPT") continue;
    element.removeAttribute("srcset");
    for (const attribute of ["src", "href"]) {
      const href = element.getAttribute(attribute);
      if (!href) continue;
      // Never expose parent-origin blob URLs to the opaque child.
      const url = await resources.asset(href);
      if (url) element.setAttribute(attribute, url); else element.removeAttribute(attribute);
    }
  }
  const bridge = dom.createElement("script");
  // DOMParser documents can have no browsing context; assigning the nonce
  // property there did not serialize an attribute in hosted Chromium. The blob
  // reparses this markup, so its CSP needs the nonce in the serialized HTML.
  bridge.setAttribute("nonce", nonce);
  bridge.textContent = bridgeScript(token);
  dom.head.prepend(bridge);
  const policy = dom.createElement("meta");
  policy.httpEquiv = "Content-Security-Policy";
  const web = allowNetwork ? " http: https:" : "";
  const script = allowScripts ? `'unsafe-inline' 'unsafe-eval'${web}` : `'nonce-${nonce}'`;
  const connect = allowNetwork ? "http: https: ws: wss:" : "'none'";
  policy.content = `default-src 'none'; script-src ${script}; style-src 'unsafe-inline' data:${web}; ` +
    `img-src data: blob:${web}; font-src data:${web}; media-src data: blob:${web}; connect-src ${connect}; ` +
    "frame-src 'none'; worker-src 'none'; object-src 'none'; form-action 'none'; base-uri 'none'";
  dom.head.prepend(policy);
  const url = URL.createObjectURL(new Blob([`<!doctype html>${dom.documentElement.outerHTML}`], { type: "text/html" }));
  return { url, token };
}
