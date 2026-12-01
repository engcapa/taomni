/* Executed in the opaque editor frame. All asset bytes come from the signed module. */
function installDrawioAssets(zip) {
  const files = fflate.unzipSync(new Uint8Array(zip));
  const URLs = new Map();
  const decoder = new TextDecoder();
  const entries = () => Object.keys(files);
  const blank = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";
  const mime = {
    png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif",
    svg: "image/svg+xml", ttf: "font/ttf", woff: "font/woff", woff2: "font/woff2",
  };
  function path(value, base = "/") {
    try {
      const url = new URL(value, "https://drawio-assets.invalid" + base);
      if (url.origin === "https://drawio-assets.invalid") return decodeURIComponent(url.pathname.slice(1));
    } catch {
      return "";
    }
    return "";
  }

  function asset(value, base) {
    if (/^(?:data:image\/|blob:null\/)/i.test(value)) return value;
    const key = path(value, base);
    const bytes = Object.hasOwn(files, key) && files[key];
    const type = mime[key.split(".").pop()];
    if (!bytes || !type) return blank;
    if (!URLs.has(key)) URLs.set(key, URL.createObjectURL(new Blob([bytes], { type })));
    return URLs.get(key);
  }

  const realSetAttribute = Element.prototype.setAttribute;
  const realSetAttributeNS = Element.prototype.setAttributeNS;
  Element.prototype.setAttribute = function(name, value) {
    const isImage = this.localName === "img" && name === "src" || this.localName === "image" && name === "href";
    return realSetAttribute.call(this, name, isImage ? asset(String(value)) : value);
  };
  Element.prototype.setAttributeNS = function(namespace, name, value) {
    return realSetAttributeNS.call(this, namespace, name,
      this.localName === "image" && /^(?:xlink:)?href$/.test(name) ? asset(String(value)) : value);
  };
  const imageSource = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, "src");
  Object.defineProperty(HTMLImageElement.prototype, "src", {
    ...imageSource,
    set(value) { imageSource.set.call(this, asset(String(value))); },
  });

  mxXmlRequest.prototype.send = function(onload, onerror) {
    const key = path(this.url);
    const bytes = this.method === "GET" && Object.hasOwn(files, key) && files[key];
    const responseText = bytes ? decoder.decode(bytes) : "";
    this.request = { readyState: 4, status: bytes ? 200 : 404, responseText };
    const complete = () => {
      if (bytes) onload?.(this);
      else if (onerror) onerror(this);
      else onload?.(this);
    };
    if (this.async) queueMicrotask(complete);
    else complete();
    return this;
  };

  const style = document.createElement("style");
  style.textContent = entries().filter((name) => name === "styles/grapheditor.css").map((name) => {
    const folder = "/" + name.slice(0, name.lastIndexOf("/") + 1);
    return decoder.decode(files[name]).replace(/url\((['"]?)([^'")]+)\1\)/g,
      (_, quote, source) => 'url("' + asset(source, folder) + '")');
  }).join("\n");
  document.head.append(style);
  return { text: (key) => decoder.decode(files[key]), asset };
}
