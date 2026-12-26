export type SelectOption = { readonly value: string; readonly label: string; readonly disabled?: boolean };

export function edgeEnabled(options: readonly SelectOption[], fromEnd = false): number {
  const step = fromEnd ? -1 : 1;
  for (let i = fromEnd ? options.length - 1 : 0; i >= 0 && i < options.length; i += step) {
    if (!options[i]?.disabled) return i;
  }
  return -1;
}

export function initialActive(options: readonly SelectOption[], value: string, preferEnd = false): number {
  const i = options.findIndex((o) => o.value === value && !o.disabled);
  return i >= 0 ? i : edgeEnabled(options, preferEnd);
}

export function stepEnabled(options: readonly SelectOption[], current: number, delta: 1 | -1, step = 1): number {
  const n = options.length;
  if (n === 0) return -1;
  if (current < 0 || current >= n) return edgeEnabled(options, delta < 0);
  if (step === 1) {
    for (let k = 1; k <= n; k++) {
      const i = (current + n + delta * k) % n;
      if (!options[i]?.disabled) return i;
    }
    return -1;
  }
  const target = Math.max(0, Math.min(n - 1, current + delta * step));
  for (let i = target; i >= 0 && i < n; i += delta) if (!options[i]?.disabled) return i;
  for (let i = target - delta; i >= 0 && i < n; i -= delta) if (!options[i]?.disabled) return i;
  return -1;
}

export function matchTypeahead(options: readonly SelectOption[], raw: string, current: number): number {
  const n = options.length;
  const query = raw.toLocaleLowerCase();
  if (n === 0 || !query) return -1;
  const search = (start: number, needle: string) => {
    for (let k = 0; k < n; k++) {
      const i = (start + k) % n;
      const o = options[i];
      if (o && !o.disabled && o.label.trimStart().toLocaleLowerCase().startsWith(needle)) return i;
    }
    return -1;
  };
  const next = current >= 0 ? (current + 1) % n : 0;
  if (query.length === 1) return search(next, query);
  const exact = search(Math.max(0, current), query);
  if (exact >= 0) return exact;
  const first = query[0];
  return first && [...query].every((c) => c === first) ? search(next, first) : -1;
}

export function computePlacement(
  trigger: { top: number; bottom: number; left: number; right: number },
  vp: { left: number; top: number; width: number; height: number },
  popupWidth: number,
  popupHeight: number,
  minPopupWidth: number,
  align: "start" | "end",
) {
  const gap = 5, margin = 8, maxList = 280;
  const maxWidth = Math.max(0, vp.width - margin * 2);
  const minWidth = Math.min(Math.max(0, minPopupWidth), maxWidth);
  const width = Math.min(Math.max(popupWidth, minWidth), maxWidth);
  const left = Math.max(vp.left + margin, Math.min(align === "end" ? trigger.right - width : trigger.left, Math.max(vp.left + margin, vp.left + vp.width - margin - width)));
  const below = Math.max(0, vp.top + vp.height - trigger.bottom - gap - margin);
  const above = Math.max(0, trigger.top - vp.top - gap - margin);
  const topSide = below < Math.min(popupHeight > 0 ? popupHeight : maxList, maxList) && above > below;
  const maxHeight = Math.min(maxList, (topSide ? above : below) || Math.max(0, vp.height - margin * 2));
  const height = Math.min(popupHeight > 0 ? popupHeight : maxHeight, maxHeight);
  const rawTop = topSide ? trigger.top - gap - height : trigger.bottom + gap;
  const top = Math.max(vp.top + margin, Math.min(rawTop, Math.max(vp.top + margin, vp.top + vp.height - margin - height)));
  return { top, left, minWidth, maxWidth, maxHeight, placement: topSide ? "top" : "bottom" };
}
