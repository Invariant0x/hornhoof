// Each packed artist asset is decoded only once for the active cast.
// Avoid making a JS array and one temporary string per byte on older engines.
export function unpack(data: string) {
  const typed = Uint8Array as typeof Uint8Array & {
    fromBase64?: (value: string) => Uint8Array<ArrayBuffer>;
  };
  if (typed.fromBase64) return typed.fromBase64(data);
  const text = atob(data);
  const bytes = new Uint8Array(text.length);
  for (let i = 0; i < text.length; i++) bytes[i] = text.charCodeAt(i);
  return bytes;
}
