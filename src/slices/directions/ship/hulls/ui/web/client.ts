import { api, apiCode, bounded } from "#api";

export type HullManifest = {
  id: string;
  version: string;
  world: string;
  builtIn: boolean;
  name: string;
  localizedNames?: Record<string, string>;
};

export type InvalidManifestDiagnostic = {
  file: string;
  reasonCode: string;
};

export type HullBinding = {
  hullId: string;
  hullVersion: string;
  hullName: string;
  pinnedAtMs: number;
  pinnedBy: string;
};

export type IntegrityStatus = "unpinned" | "matched" | "missing" | "version-mismatch";

export type HullCatalogResponse = {
  hulls: HullManifest[];
  requiresChoice: boolean;
  defaultHullId: string;
  invalidManifests: InvalidManifestDiagnostic[];
};

export type HullStateResponse = {
  revision: number;
  status: IntegrityStatus;
  binding: HullBinding | null;
  installedVersion: string | null;
  hulls: HullManifest[];
  requiresChoice: boolean;
  defaultHullId: string;
  invalidManifests: InvalidManifestDiagnostic[];
};

export type PendingHullDraft = {
  hullId: string;
  hullVersion: string;
  hullName: string;
  shipName?: string;
};

export const BASE = "/api/directions/ship/hulls";
const PENDING_HULL_KEY = "hornhoof.pending-hull.v1";
const REQUEST_TIMEOUT_MS = 12_000;

export function readPendingHullDraft(): PendingHullDraft | null {
  try {
    const raw = sessionStorage.getItem(PENDING_HULL_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<PendingHullDraft>;
    if (
      typeof parsed?.hullId === "string" &&
      parsed.hullId.trim() &&
      typeof parsed?.hullVersion === "string" &&
      parsed.hullVersion.trim() &&
      typeof parsed?.hullName === "string" &&
      parsed.hullName.trim()
    ) {
      return {
        hullId: parsed.hullId.trim(),
        hullVersion: parsed.hullVersion.trim(),
        hullName: parsed.hullName.trim(),
        ...(typeof parsed.shipName === "string" && parsed.shipName.trim()
          ? { shipName: parsed.shipName.trim() }
          : {}),
      };
    }
    return null;
  } catch {
    return null;
  }
}

export function writePendingHullDraft(draft: PendingHullDraft | null): void {
  try {
    if (!draft) {
      sessionStorage.removeItem(PENDING_HULL_KEY);
    } else {
      sessionStorage.setItem(PENDING_HULL_KEY, JSON.stringify(draft));
    }
  } catch {
    // Ignore storage unavailability in private contexts.
  }
}

export const extractErrorCode: (error: unknown) => string | undefined = apiCode;

export async function fetchHullCatalog(signal?: AbortSignal): Promise<HullCatalogResponse> {
  return api<HullCatalogResponse>(`${BASE}/catalog`, { signal: bounded(signal, REQUEST_TIMEOUT_MS) });
}

export async function fetchHullState(signal?: AbortSignal): Promise<HullStateResponse> {
  return api<HullStateResponse>(BASE, { signal: bounded(signal, REQUEST_TIMEOUT_MS) });
}

/**
 * A write of the hull. Another window may have written first (`revision_conflict`): the hull is read again; what was
 * to be written standing there is a success, else it is written once more.
 */
async function writeHull(path: string, payload: object, hullId: string, hullVersion: string): Promise<HullStateResponse> {
  const send = (body: object) =>
    api<HullStateResponse>(`${BASE}/${path}`, {
      method: "POST",
      body: JSON.stringify(body),
      signal: bounded(undefined, REQUEST_TIMEOUT_MS),
    });
  try {
    return await send(payload);
  } catch (error) {
    if (apiCode(error) !== "revision_conflict") throw error;
    const now = await fetchHullState();
    if (now.binding?.hullId === hullId && now.binding.hullVersion === hullVersion) return now;
    return send({ ...payload, expectedRevision: now.revision });
  }
}

export async function selectHull(payload: {
  hullId: string;
  hullVersion: string;
  expectedRevision?: number;
}): Promise<HullStateResponse> {
  return writeHull("select", payload, payload.hullId, payload.hullVersion);
}

export async function recoverHull(payload: {
  confirmHullId: string;
  targetHullId: string;
  targetHullVersion: string;
  expectedRevision: number;
}): Promise<HullStateResponse> {
  return writeHull("recover", payload, payload.targetHullId, payload.targetHullVersion);
}

/** The draft kept for recovering a failed pin: the chosen hull and the ship's name. */
export const pinDraft = (hull: { id: string; version: string; name: string }, shipName: string): PendingHullDraft => ({
  hullId: hull.id,
  hullVersion: hull.version,
  hullName: hull.name,
  shipName,
});
