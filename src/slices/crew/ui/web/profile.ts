import type { Connection, Directory, Member, ModelOption } from "@contract";
import { availableConnections, operational } from "./connectionFlow";

export type Effort = NonNullable<Member["effort"]>;
type ExplicitEffort = Exclude<Effort, "auto">;

const basic: readonly Effort[] = ["auto"];
const knownEfforts: readonly ExplicitEffort[] = ["low", "medium", "high", "xhigh"];
const standard: readonly ExplicitEffort[] = ["low", "medium", "high"];
const deep: readonly ExplicitEffort[] = [...standard, "xhigh"];
const anthropic: readonly ModelOption[] = [
  { id: "claude-opus", name: "Claude Opus", efforts: deep, default: true },
  { id: "claude-sonnet", name: "Claude Sonnet", efforts: standard },
  { id: "claude-haiku", name: "Claude Haiku", efforts: [] },
];

export function dynamicModels(provider?: string): boolean {
  return provider === "Codex" || provider === "ChatGPT" || provider === "Antigravity";
}
export function normalizeModels(raw: readonly ModelOption[]): ModelOption[] {
  const seen = new Set<string>();
  return raw.flatMap((item) => {
    const id = typeof item?.id === "string" ? item.id.trim() : "";
    if (!id || seen.has(id)) return [];
    seen.add(id);
    const name = typeof item.name === "string" && item.name.trim() ? item.name.trim() : id;
    const efforts = Array.isArray(item.efforts)
      ? [...new Set(item.efforts.filter((e): e is ExplicitEffort => knownEfforts.includes(e)))]
      : [];
    return [{ id, name, efforts, default: Boolean(item.default) }];
  });
}
export function modelBinding(
  data: Directory,
  member?: Member,
  confirmed: readonly Connection[] = availableConnections(data),
): { account: Connection; key: string } | undefined {
  if (!member || !operational(data, member, confirmed)) return;
  const account = confirmed.find(
    (c) => c.id === member.subscriptionId && (!member.machineId || member.machineId === c.machineId),
  );
  const profileId = account?.profileId?.trim(),
    machineId = account?.machineId?.trim();
  if (!account?.enabled || !profileId || !machineId || !dynamicModels(account.provider)) return;
  return {
    account,
    key: `${member.id}\0${account.id}\0${profileId}\0${account.provider}\0${machineId}`,
  };
}
export function modelsFor(provider?: string): readonly ModelOption[] {
  return provider === "Claude" ? anthropic : [];
}
export function effortsFor(
  provider?: string,
  model?: string,
  catalog?: readonly ModelOption[],
): readonly Effort[] {
  const models = catalog ?? modelsFor(provider);
  const chosen = model
    ? models.find((option) => option.id === model)
    : (models.find((option) => option.default) ?? models[0]);
  return chosen?.efforts.length ? ["auto", ...chosen.efforts] : basic;
}

// Keep compatible model settings when an agent changes subscription or catalog updates.
export function compatibleMember(
  member: Member,
  provider?: string,
  catalog?: readonly ModelOption[],
): Member {
  if (member.kind !== "agent" || (!member.model && !member.effort)) return member;
  if (dynamicModels(provider) && catalog === undefined) return member;
  const available = catalog ?? modelsFor(provider);
  if (!available.length || (member.model && !available.some((option) => option.id === member.model))) {
    const { model: _model, effort: _effort, ...rest } = member;
    return rest;
  }
  if (member.effort && !effortsFor(provider, member.model, available).includes(member.effort))
    return { ...member, effort: "auto" };
  return member;
}

export const maxPhotoLength = 64 * 1024;
export function localPhoto(src?: string) {
  return src &&
    src.length <= maxPhotoLength &&
    /^data:image\/(?:jpeg|webp|png);base64,[a-zA-Z0-9+/]+=*$/.test(src)
    ? src
    : undefined;
}

// A small thumbnail in the proportion of the picture is the only representation persisted by the host.
export async function thumbnail(file: File) {
  if (!["image/png", "image/jpeg", "image/webp"].includes(file.type))
    throw Error("Выберите PNG, JPEG или WebP.");
  if (file.size > 8 * 1024 * 1024) throw Error("Выберите изображение до 8 МБ.");
  const image = await createImageBitmap(file).catch(() => {
    throw Error("Не удалось открыть изображение.");
  });
  try {
    const canvas = document.createElement("canvas");
    const side = Math.max(image.width, image.height);
    const scale = Math.min(1, 224 / (side || 1));
    canvas.width = Math.max(1, Math.round(image.width * scale));
    canvas.height = Math.max(1, Math.round(image.height * scale));
    const ctx = canvas.getContext("2d");
    if (!ctx || !side) throw Error("Не удалось обработать фотографию.");
    ctx.fillStyle = "#102335";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.imageSmoothingQuality = "high";
    ctx.drawImage(image, 0, 0, image.width, image.height, 0, 0, canvas.width, canvas.height);
    for (const quality of [0.86, 0.69, 0.48]) {
      const result = localPhoto(canvas.toDataURL("image/jpeg", quality));
      if (result) return result;
    }
    throw Error("Выберите фотографию меньшего размера.");
  } finally {
    image.close();
  }
}

/** What the card of a saved member offers; the host and the server check the same rights again. */
export function cardActions(input: {
  member?: Member;
  terminal: boolean;
  exclude: boolean;
}) {
  const { member } = input;
  const excluded = !!member?.excluded;
  const agent = !!member && member.kind === "agent" && !excluded;
  return {
    excluded,
    terminal: agent && input.terminal,
    exclude: agent && input.exclude,
  };
}
