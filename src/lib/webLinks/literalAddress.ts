/** WHATWG's URL has already canonically serialized IP literals. No DNS/network lookup. */
export function literalAddress(hostname: string): { loopback: boolean; invalid: boolean } {
  const host = hostname.toLowerCase().replace(/\.+$/, "");
  const none = { loopback: false, invalid: false };
  const v4 = (a: number, b: number, c: number, d: number) => ({
    loopback: a === 127,
    invalid: a === 0 || a >= 224 || (a === 169 && b === 254 && c === 169 && d === 254),
  });
  if (host === "localhost" || host.endsWith(".localhost")) return { ...none, loopback: true };
  if (/^\d+\.\d+\.\d+\.\d+$/.test(host)) {
    const parts = host.split(".").map(Number);
    return v4(parts[0], parts[1], parts[2], parts[3]);
  }
  if (!host.startsWith("[") || !host.endsWith("]")) return none;
  const hex = host.slice(1, -1);
  if (hex === "::1") return { ...none, loopback: true };
  const mapped = /^::ffff:([0-9a-f]{1,4}):([0-9a-f]{1,4})$/.exec(hex);
  if (mapped) {
    const hi = parseInt(mapped[1], 16), lo = parseInt(mapped[2], 16);
    return v4(hi >> 8, hi & 255, lo >> 8, lo & 255);
  }
  const a = parseInt(hex.split(":")[0] || "0", 16);
  return { ...none, invalid: !((a & 0xe000) === 0x2000 || (a & 0xfe00) === 0xfc00
    || (a & 0xffc0) === 0xfe80 || (a & 0xffc0) === 0xfec0) };
}
