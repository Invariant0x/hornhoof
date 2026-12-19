// The public header is format (1), revision (4, big endian), random salt (16)
// and a fresh random IV (12). Only the browser receives the derived key.
export const storageName = "hornhoof.private.vault.v2";
export const maxEnvelope = 1_048_576;
const encoder = new TextEncoder();
const version = 2,
  saltStart = 5,
  ivStart = 21,
  header = 33;
type Bytes = Uint8Array<ArrayBuffer>;
export type Seal = Readonly<{ key: CryptoKey; salt: Bytes; scope: string }>;
export class InvalidEnvelope extends Error {}
export class WrongPassword extends Error {}
export class Overflow extends Error {}

function pack(bytes: Bytes) {
  let packed = "";
  for (let i = 0; i < bytes.length; i += 8192)
    packed += String.fromCharCode(...bytes.subarray(i, i + 8192));
  return btoa(packed);
}
function unpack(blob: string) {
  if (blob.length > maxEnvelope) throw new InvalidEnvelope();
  try {
    const bytes = Uint8Array.from(atob(blob), (ch) => ch.charCodeAt(0));
    if (bytes.length < header + 18 || bytes[0] !== version || pack(bytes) !== blob)
      throw new InvalidEnvelope();
    return bytes;
  } catch {
    throw new InvalidEnvelope();
  }
}
export function revision(blob: string) {
  const n = new DataView(unpack(blob).buffer).getUint32(1);
  if (!n) throw new InvalidEnvelope();
  return n;
}

async function derive(password: string, salt: Bytes, scope: string): Promise<Seal> {
  const input = encoder.encode(password);
  try {
    const material = await crypto.subtle.importKey("raw", input, "PBKDF2", false, ["deriveKey"]);
    const key = await crypto.subtle.deriveKey(
      { name: "PBKDF2", hash: "SHA-256", iterations: 600_000, salt },
      material,
      { name: "AES-GCM", length: 256 },
      false,
      ["encrypt", "decrypt"],
    );
    return { key, salt, scope };
  } finally {
    input.fill(0);
  }
}
export function createSeal(password: string, scope: string) {
  return derive(password, crypto.getRandomValues(new Uint8Array(16)), scope);
}
function parameters(bytes: Bytes, scope: string): AesGcmParams {
  // Bind the clear header and account to the tag, including the revision.
  const binding = encoder.encode(storageName + "|" + scope);
  const additionalData = new Uint8Array(ivStart + binding.length);
  additionalData.set(bytes.subarray(0, ivStart));
  additionalData.set(binding, ivStart);
  return { name: "AES-GCM", iv: bytes.subarray(ivStart, header), additionalData, tagLength: 128 };
}
export async function encrypt(seal: Seal, value: unknown, next: number) {
  if (!Number.isInteger(next) || next < 1 || next > 0xffffffff) throw new Overflow();
  const input = encoder.encode(JSON.stringify(value));
  try {
    const envelope = new Uint8Array(header + input.length + 16);
    if (envelope.length > (maxEnvelope * 3) / 4) throw new Overflow();
    envelope[0] = version;
    new DataView(envelope.buffer).setUint32(1, next);
    envelope.set(seal.salt, saltStart);
    crypto.getRandomValues(envelope.subarray(ivStart, header));
    const cipher = await crypto.subtle.encrypt(parameters(envelope, seal.scope), seal.key, input);
    envelope.set(new Uint8Array(cipher), header);
    return pack(envelope);
  } finally {
    input.fill(0);
  }
}
async function read(seal: Seal, bytes: Bytes) {
  const plain = new Uint8Array(
    await crypto.subtle
      .decrypt(parameters(bytes, seal.scope), seal.key, bytes.subarray(header))
      .catch(() => {
        throw new WrongPassword();
      }),
  );
  try {
    const value: unknown = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(plain));
    return value;
  } catch {
    throw new InvalidEnvelope();
  } finally {
    plain.fill(0);
  }
}
export function decrypt(seal: Seal, blob: string) {
  return read(seal, unpack(blob));
}
export async function unlock(password: string, blob: string, scope: string) {
  const bytes = unpack(blob);
  const seal = await derive(password, bytes.slice(saltStart, ivStart), scope);
  return { seal, value: await read(seal, bytes) };
}
