// Short immutable URLs keep a multi-megabyte sprite sheet out of every
// React style update. The browser releases them with the document.
export function portraitUrl(source: string) {
  if (!source.startsWith("data:image/")) return source;
  const raw = source.slice(source.indexOf(",") + 1);
  const decode = (Uint8Array as { fromBase64?: (s: string) => Uint8Array<ArrayBuffer> }).fromBase64;
  const bits = decode ? decode(raw) : Uint8Array.from(atob(raw), (c) => c.charCodeAt(0));
  return URL.createObjectURL(new Blob([bits], { type: source.slice(5, source.indexOf(";")) }));
}
