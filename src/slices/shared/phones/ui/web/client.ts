// Adapted from Hornhoof V1 packages/protocol/src/phones.ts. No shell,
// arbitrary endpoint, package, URL, account or credentials belong here.
import { api, ApiError, bounded } from "#api";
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
const root = "/api/shared/phones";
const errors = [
  "invalid",
  "denied",
  "unavailable",
  "timeout",
  "unverified",
  "changed",
  "gone",
  "busy",
  "screen",
  "text",
  "photo",
  "share",
  "phone_key_unavailable",
  "phone_adb_down",
  "phone_busy",
  "phone_not_allowed",
  "code",
  "not_seen",
  "paired_unseen",
] as const;
export type Problem = (typeof errors)[number];
export function problem(error: unknown): Problem {
  if (error instanceof ApiError) {
    // A 403 about the phone, not about who is at this computer: it is asked before the rule for 403.
    if (error.message === "phone_not_allowed") return "phone_not_allowed";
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

const REQUEST_TIMEOUT_MS = 12000;
export const open = (device: string, draft: boolean, signal: AbortSignal) =>
  api<Opened>(root + "/open", {
    method: "POST",
    body: JSON.stringify({ device, draft }),
    signal: bounded(signal, REQUEST_TIMEOUT_MS),
  });
export const stop = (session: string) =>
  api<void>(root + "/stop", {
    method: "POST",
    body: JSON.stringify({ session }),
    keepalive: true,
  }).catch(() => {
    /* Lease expires independently. */
  });
export const act = (session: string, operation: Operation, signal: AbortSignal) =>
  api<void>(root + "/action", {
    method: "POST",
    body: JSON.stringify({ session, operation }),
    signal: bounded(signal, 30000),
  });

// #api expects JSON; the screen comes as bytes, under the same same-origin policy.
async function bytes(path: string, session: string, signal: AbortSignal) {
  const response = await fetch(root + path, {
    method: "POST",
    mode: "same-origin",
    redirect: "error",
    cache: "no-store",
    credentials: "same-origin",
    headers: { "X-Hornhoof": "bridge", "Content-Type": "application/json" },
    body: JSON.stringify({ session }),
    signal,
  });
  if (!response.ok) {
    const body = await response.json().catch(() => null);
    throw new ApiError(response.status, body?.error ?? "unavailable");
  }
  return response;
}

export async function frame(session: string, signal: AbortSignal): Promise<Blob> {
  const response = await bytes("/frame", session, bounded(signal, REQUEST_TIMEOUT_MS));
  if (response.headers.get("content-type") !== "image/png") throw new ApiError(502, "screen");
  const image = await response.blob();
  if (!image.size || image.size > 16 * 1024 * 1024) throw new ApiError(502, "screen");
  return image;
}

/** The video of the screen as it comes, and the size of the screen that presses are placed on. */
export async function video(session: string, signal: AbortSignal) {
  const response = await bytes("/video", session, signal);
  const [width, height] = (response.headers.get("x-phone-size") ?? "").split("x").map(Number);
  if (!response.body || !width || !height) throw new ApiError(502, "screen");
  return { width, height, body: response.body.getReader() };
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
        ms: Math.round(Math.min(5000, Math.max(30, elapsed))),
      };
}

// The phones of the project's registry, as the server tells them. `mine` marks who added a phone.
export type Registered = {
  id: string;
  name: string;
  owner: { id: string; name: string };
  lending: boolean;
  state: "offline" | "owner" | "busy" | "available";
  online: boolean;
  problem?: string | null;
  /** The machine that reports the phone; null for a phone of this computer. */
  machine?: string | null;
  model?: string | null;
  transport?: "usb" | "wifi" | null;
  mine?: true;
  /** The name of the agent that holds it. */
  holder?: string | null;
  /** The id its screen is opened by; only for a phone of this computer that is on line. */
  screen?: string | null;
};
/** A phone seen on this computer (`here`) or on a machine of the project that the project does not have. */
export type Offered = {
  ref: string;
  model: string | null;
  transport: string;
  /** Seen but not yet ready: not paired over Wi-Fi, or the person has not allowed the cable. */
  state?: "unpaired" | "unauthorized";
  address?: string;
};
const registry = root + "/phones";
const at = (id: string) => registry + "/" + encodeURIComponent(id);
export const registered = (signal: AbortSignal) =>
  api<{ phones: Registered[] }>(registry, { signal: bounded(signal, 8000) });
export const offered = (signal: AbortSignal) =>
  api<Offered[]>(registry + "/reported", { signal: bounded(signal, 8000) });
export const add = (device: string, name: string) =>
  api<Registered>(registry, { method: "POST", body: JSON.stringify({ device, name }) });
export const lend = (id: string, lending: boolean) =>
  api<Registered>(at(id) + (lending ? "/resume" : "/stop"), { method: "POST" });
/** `code` is the six digits of the phone or the password of the QR, `service` the name the QR gave the phone. */
export type Pairing = { code?: string; address?: string; service?: string };
/** Pairs a phone over Wi-Fi, or only connects to an address, and adds it. */
export const pair = (body: Pairing) =>
  api<Registered>(registry + "/pair", {
    method: "POST",
    body: JSON.stringify(body),
    signal: AbortSignal.timeout(60000),
  });
export function validInput(text: string) {
  return text.length > 0 && text.length <= 512 && [...text].every((c) => c >= " ");
}
