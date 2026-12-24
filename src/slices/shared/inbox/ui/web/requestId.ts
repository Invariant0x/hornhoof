function hash32(input: string, seed: number): string {
  let h = seed >>> 0;
  for (let i = 0; i < input.length; i += 1) {
    h ^= input.charCodeAt(i);
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h.toString(16).padStart(8, "0");
}

export function createInstanceScope(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID().replace(/-/g, "").slice(0, 16);
  }
  return `${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 10)}`;
}

export function createTurnKeyGenerator(instance = createInstanceScope()): () => string {
  let seq = 0;
  return () => `${instance}:${++seq}`;
}

export function stableRequestId(scope: string, recipientId: string, turnKey: string, text: string): string {
  const cleanScope = scope.replace(/[^a-zA-Z0-9_-]/g, "").slice(0, 16) || "req";
  const payload = `${scope}\u0000${recipientId}\u0000${turnKey}\u0000${text.trim()}`;
  const a = hash32(payload, 0x811c9dc5);
  const b = hash32(payload, 0x9e3779b9);
  return `${cleanScope}_${a}${b}`;
}
