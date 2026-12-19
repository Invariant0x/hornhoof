// Adapted from Hornhoof V1 packages/protocol/src/phones.ts. No shell,
// arbitrary endpoint, package, URL, account or credentials belong here.
import { api, ApiError } from "#api";
export type Device = {
  id: string;
  model: string | null;
  status: "device" | "offline" | "unauthorized" | "unverified";
  wireless: boolean;
};
export type Opened = { session: string; device: Device };
export type Point = { x: number; y: number };
export type Operation =
  | ({ kind: "tap" } & Point)
  | ({ kind: "swipe"; toX: number; toY: number; ms: number } & Point)
  | { kind: "key"; key: "back" | "home" }
  | { kind: "text"; text: string }
  | { kind: "draft"; text: string; photo?: string };
export type Frame = { sequence: number; image: Blob; at: Date };
const root = "/api/workspace/phones";
const errors = [
  "invalid",
  "denied",
  "unavailable",
  "timeout",
  "unverified",
  "changed",
  "gone",
  "busy",
  "stale",
  "screen",
  "text",
  "photo",
  "share",
] as const;
export type Problem = (typeof errors)[number];
export function problem(error: unknown): Problem {
  if (error instanceof ApiError) {
    if (error.status === 401 || error.status === 403) return "denied";
    if (error.status === 504) return "timeout";
    const known = errors.find((k) => k === error.message);
    if (known) return known;
  }
  if (error && typeof error === "object" && "name" in error && error.name === "TimeoutError") {
    return "timeout";
  }
  return "unavailable";
}

const bounded = (signal: AbortSignal, timeout = 12000) =>
  AbortSignal.any([signal, AbortSignal.timeout(timeout)]);
export const list = (signal: AbortSignal) =>
  api<{ devices: Device[] }>(root, { signal: bounded(signal, 8000) });
export const open = (device: string, draft: boolean, signal: AbortSignal) =>
  api<Opened>(root + "/open", {
    method: "POST",
    body: JSON.stringify({ device, draft }),
    signal: bounded(signal),
  });
export const stop = (session: string) =>
  api<void>(root + "/stop", {
    method: "POST",
    body: JSON.stringify({ session }),
    keepalive: true,
  }).catch(() => {
    /* Lease expires independently. */
  });
export const act = (session: string, sequence: number, operation: Operation, signal: AbortSignal) =>
  api<void>(root + "/action", {
    method: "POST",
    body: JSON.stringify({ session, sequence, operation }),
    signal: bounded(signal, 30000),
  });

export async function frame(session: string, signal: AbortSignal): Promise<Frame> {
  // #api expects JSON. Preserve its same-origin policy for binary PNGs.
  const response = await fetch(root + "/frame", {
    method: "POST",
    mode: "same-origin",
    redirect: "error",
    cache: "no-store",
    credentials: "same-origin",
    headers: { "X-Hornhoof": "bridge", "Content-Type": "application/json", Accept: "image/png" },
    body: JSON.stringify({ session }),
    signal: bounded(signal),
  });
  if (!response.ok) {
    const body = await response.json().catch(() => null);
    throw new ApiError(response.status, body?.error ?? "unavailable");
  }
  const sequence = Number(response.headers.get("x-phone-sequence"));
  if (
    response.headers.get("content-type") !== "image/png" ||
    !Number.isSafeInteger(sequence) ||
    sequence <= 0
  )
    throw new ApiError(502, "screen");
  const image = await response.blob();
  if (!image.size || image.size > 16 * 1024 * 1024) throw new ApiError(502, "screen");
  return { sequence, image, at: new Date() };
}

export function point(
  rect: Pick<DOMRect, "width" | "height" | "left" | "top">,
  width: number,
  height: number,
  clientX: number,
  clientY: number,
): Point | undefined {
  if (!width || !height || rect.width <= 0 || rect.height <= 0) return;
  const x = (clientX - rect.left) / rect.width;
  const y = (clientY - rect.top) / rect.height;
  if (!(0 <= x && x < 1 && 0 <= y && y < 1)) return;
  return { x: Math.floor(x * width), y: Math.floor(y * height) };
}
export function gesture(start: Point, end: Point, cssDistance: number, elapsed: number): Operation {
  return cssDistance < 6
    ? { kind: "tap", ...start }
    : {
        kind: "swipe",
        ...start,
        toX: end.x,
        toY: end.y,
        ms: Math.round(Math.min(1000, Math.max(70, elapsed))),
      };
}
export function validInput(text: string) {
  return text.length > 0 && text.length <= 512 && /^[ -~]+$/.test(text);
}
