import { Badge, Button, CutFrame, Notice, Select, type SelectOption } from "#controls";
import { useLocale } from "#locale";
import type { Feature, Furnishing, FurnitureLayout, FurniturePlacement } from "@contract";
import { Archive, ArchiveRestore, RotateCcw, RotateCw, Save, X } from "lucide-react";
import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { EquipmentGlyph, openDeckPath, roomDoors, type GlyphClasses } from "./blueprint";
import styles from "./decor.module.css";
import { crewMark, itemLabel, reasonMessage, tr } from "./labels";
import {
  CELL_PITCH,
  DOOR_CLEARANCE,
  applyPlacement,
  canonicalizeLayout,
  decodeDeck,
  findValidSpot,
  footprint,
  isHomePose,
  layoutsEqual,
  nudgeItem,
  ownedFurnishings,
  placedBy,
  placement,
  rebaseLayout,
  resetLayout,
  rotateItem,
  sameLayout,
  snap,
  spaceById,
  storeItem,
  validatePlacement,
} from "./model";

export { furnishings, placement } from "./model";

export type DecorRoom = { id: number; name: string };
export type DecorProps = Partial<Feature> & {
  rooms?: readonly DecorRoom[];
  initial?: FurnitureLayout;
  onPreview?: (layout: FurnitureLayout) => void;
  onSave?: (layout: FurnitureLayout) => Promise<boolean>;
  onClose?: () => void;
  paused?: boolean;
  /** Crew member id → display name, for the "Crew moved this" mark. */
  crew?: Readonly<Record<string, string>>;
};

type DragState = {
  code: number;
  pointerId: number;
  offsetX: number;
  offsetY: number;
  ghost: FurniturePlacement | null;
};

const PAD = 0.65;
const DOOR_HALF = 0.46;
const DOOR_JAMB = 0.09;
const DOOR_RAIL = 0.036;

const GLYPH_CLASSES: GlyphClasses = {
  frame: styles.glyphFrame!,
  solid: styles.glyphSolid!,
  line: styles.glyphLine!,
  accent: styles.glyphAccent!,
  notch: styles.glyphNotch!,
};

export default function View({
  rooms = [],
  initial,
  onPreview,
  onSave,
  onClose,
  paused = false,
  crew = {},
}: DecorProps) {
  const { language } = useLocale();
  const uid = useId();
  const validRooms = useMemo(() => {
    const seen = new Set<number>();
    return rooms.filter((r) => {
      if (!spaceById(r.id) || seen.has(r.id)) return false;
      seen.add(r.id);
      return true;
    });
  }, [rooms]);
  const roomIds = useMemo(() => validRooms.map((r) => r.id), [validRooms]);
  const roomNameById = useMemo(() => new Map(validRooms.map((r) => [r.id, r.name])), [validRooms]);

  const initialCanonical = useMemo(() => canonicalizeLayout(roomIds, initial), [roomIds, initial]);
  const [committed, setCommitted] = useState<FurnitureLayout>(initialCanonical);
  const [draft, setDraft] = useState<FurnitureLayout>(initialCanonical);
  const [seen, see] = useState(initialCanonical);
  if (!sameLayout(seen, initialCanonical)) {
    see(initialCanonical);
    setCommitted(initialCanonical);
    setDraft(rebaseLayout(committed, draft, initialCanonical));
  }
  // The deck behind the editor shows the draft, also the one just laid over a changed record.
  useEffect(() => onPreview?.(draft), [seen]);
  const [activeRoomId, setActiveRoomId] = useState<number>(() => validRooms[0]?.id ?? 0);
  const owned = useMemo(() => ownedFurnishings(draft.rooms), [draft.rooms]);
  const [selectedCode, setSelectedCode] = useState<number | null>(() => owned[0]?.code ?? null);
  const [hint, setHint] = useState<{ text: string; error: boolean } | null>(null);
  const [saving, setSaving] = useState(false);
  const [drag, setDrag] = useState<DragState | null>(null);
  const svgRef = useRef<SVGSVGElement | null>(null);

  if (validRooms.length === 0) {
    return (
      <section className={styles.editor} aria-label={tr("Расстановка оборудования", language)}>
        <CutFrame as="div" className={styles.emptyState}>
          <h2 className={styles.title}>{tr("Расстановка оборудования", language)}</h2>
          <p className={styles.emptyText}>{tr("Нет доступных отсеков для расстановки.", language)}</p>
          {onClose && (
            <Button onClick={onClose}>
              <X />
              {tr("Закрыть", language)}
            </Button>
          )}
        </CutFrame>
      </section>
    );
  }

  const currentRoomId = roomNameById.has(activeRoomId) ? activeRoomId : validRooms[0]!.id;
  const room = spaceById(currentRoomId)!;
  const deck = decodeDeck(room.id, draft.rooms);
  const dirty = !layoutsEqual(draft, committed);
  const selectedItem: Furnishing | undefined =
    owned.find((item) => item.code === selectedCode) ?? owned[0];
  const selectedPlacement = selectedItem ? placement(draft, selectedItem) : null;

  const roomOptions: SelectOption[] = validRooms.map((r) => ({
    value: String(r.id),
    label: r.name,
  }));

  const itemsInRoom = owned
    .map((item) => ({ item, pose: placement(draft, item) }))
    .filter(({ pose }) => !pose.hidden && pose.room === room.id);

  function commitDraft(next: FurnitureLayout, clearHint = true) {
    setDraft(next);
    if (clearHint) setHint(null);
    onPreview?.(next);
  }

  function placeInRoom(item: Furnishing, primaryRoomId: number, preferredTurn: number, fallbackRoomId?: number) {
    const spot =
      findValidSpot(draft, item, primaryRoomId, preferredTurn) ??
      (fallbackRoomId !== undefined && fallbackRoomId !== primaryRoomId
        ? findValidSpot(draft, item, fallbackRoomId, preferredTurn)
        : null);
    if (!spot) {
      setHint({ text: tr("В выбранном отсеке нет свободного места для этого предмета.", language), error: true });
      return;
    }
    const res = applyPlacement(draft, spot);
    if (res.reason !== "ok") {
      setHint({ text: reasonMessage(res.reason, language), error: true });
      return;
    }
    setActiveRoomId(spot.room);
    commitDraft(res.layout);
  }

  function selectItem(item: Furnishing) {
    setSelectedCode(item.code);
    setHint(null);
    const pose = placement(draft, item);
    if (!pose.hidden && roomNameById.has(pose.room)) {
      setActiveRoomId(pose.room);
    }
  }

  function handleRotate(delta = 1) {
    if (paused || !selectedItem) return;
    const res = rotateItem(draft, selectedItem.code, delta);
    if (res.reason !== "ok") {
      setHint({ text: reasonMessage(res.reason, language), error: true });
      return;
    }
    commitDraft(res.layout);
  }

  function handleStoreOrRecover() {
    if (paused || !selectedItem || !selectedPlacement) return;
    if (!selectedPlacement.hidden) {
      commitDraft(storeItem(draft, selectedItem.code));
      return;
    }
    const preferredRoom = roomNameById.has(selectedItem.room) ? selectedItem.room : currentRoomId;
    placeInRoom(selectedItem, preferredRoom, 0, currentRoomId);
  }

  function handleTransferRoom(nextValue: string) {
    if (paused || !selectedItem) return;
    const targetRoomId = Number(nextValue);
    if (!Number.isInteger(targetRoomId) || !roomNameById.has(targetRoomId)) return;
    const currentPose = placement(draft, selectedItem);
    if (!currentPose.hidden && currentPose.room === targetRoomId) return;
    placeInRoom(selectedItem, targetRoomId, currentPose.hidden ? 0 : currentPose.turn);
  }

  function handleReset() {
    if (paused) return;
    commitDraft(resetLayout(draft.rooms));
  }

  function handleCancel() {
    setDrag(null);
    if (!layoutsEqual(draft, committed)) {
      setDraft(committed);
      onPreview?.(committed);
    }
    onClose?.();
  }

  async function handleSave() {
    if (paused || saving || !onSave) return;
    setSaving(true);
    setHint(null);
    try {
      const ok = await onSave(draft);
      if (ok) {
        setCommitted(draft);
        setHint({ text: tr("Планировка сохранена.", language), error: false });
      } else {
        setHint({ text: tr("Не удалось сохранить планировку.", language), error: true });
      }
    } catch {
      setHint({ text: tr("Не удалось сохранить планировку.", language), error: true });
    } finally {
      setSaving(false);
    }
  }

  const roomLeft = room.x - room.w * 0.5;
  const roomTop = -(room.y + room.d * 0.5);
  const vbX = roomLeft - PAD;
  const vbY = roomTop - PAD;
  const vbW = room.w + PAD * 2;
  const vbH = room.d + PAD * 2;

  function clientToWorld(clientX: number, clientY: number): [number, number] | null {
    const svg = svgRef.current;
    if (!svg) return null;
    const ctm = typeof svg.getScreenCTM === "function" ? svg.getScreenCTM() : null;
    if (ctm && typeof DOMPoint === "function") {
      const pt = new DOMPoint(clientX, clientY).matrixTransform(ctm.inverse());
      return [pt.x, -pt.y];
    }
    const rect = svg.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return null;
    const scale = Math.min(rect.width / vbW, rect.height / vbH);
    const ox = rect.left + (rect.width - vbW * scale) * 0.5;
    const oy = rect.top + (rect.height - vbH * scale) * 0.5;
    return [vbX + (clientX - ox) / scale, -(vbY + (clientY - oy) / scale)];
  }

  function handleItemPointerDown(item: Furnishing, pose: FurniturePlacement, e: PointerEvent<SVGGElement>) {
    setSelectedCode(item.code);
    e.currentTarget.focus?.();
    if (paused) return;
    e.stopPropagation();
    const world = clientToWorld(e.clientX, e.clientY);
    if (!world) return;
    e.currentTarget.setPointerCapture?.(e.pointerId);
    setDrag({
      code: item.code,
      pointerId: e.pointerId,
      offsetX: world[0] - pose.x,
      offsetY: world[1] - pose.y,
      ghost: null,
    });
  }

  function handleItemPointerMove(item: Furnishing, e: PointerEvent<SVGGElement>) {
    if (paused || !drag || drag.code !== item.code || drag.pointerId !== e.pointerId) return;
    const world = clientToWorld(e.clientX, e.clientY);
    if (!world) return;
    const current = placement(draft, item);
    if (current.hidden) return;
    let targetX = snap(world[0] - drag.offsetX);
    let targetY = snap(world[1] - drag.offsetY);
    if (
      current.room === item.room &&
      current.turn === 0 &&
      Math.hypot(targetX - item.pivot[0], targetY - item.pivot[1]) <= CELL_PITCH * 0.75
    ) {
      targetX = item.pivot[0];
      targetY = item.pivot[1];
    }
    const candidate: FurniturePlacement = {
      code: item.code,
      room: room.id,
      x: targetX,
      y: targetY,
      turn: current.turn,
    };
    const reason = validatePlacement(draft, candidate);
    if (reason === "ok") {
      const res = applyPlacement(draft, candidate);
      if (res.reason === "ok") {
        commitDraft(res.layout);
        if (drag.ghost) setDrag({ ...drag, ghost: null });
      }
    } else {
      setDrag({ ...drag, ghost: candidate });
      setHint({ text: reasonMessage(reason, language), error: true });
    }
  }

  function endDrag(e: PointerEvent<SVGGElement>) {
    if (!drag || drag.pointerId !== e.pointerId) return;
    if (e.currentTarget.hasPointerCapture?.(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    setDrag(null);
  }

  function handleStageKeyDown(e: KeyboardEvent<HTMLDivElement>) {
    if (e.key === "Escape") {
      if (drag || hint?.error) {
        e.preventDefault();
        setDrag(null);
        setHint(null);
      }
      return;
    }
    if (paused || !selectedItem || !selectedPlacement || selectedPlacement.hidden) return;
    let dx = 0;
    let dy = 0;
    if (e.key === "ArrowLeft") dx = -CELL_PITCH;
    else if (e.key === "ArrowRight") dx = CELL_PITCH;
    else if (e.key === "ArrowUp") dy = CELL_PITCH;
    else if (e.key === "ArrowDown") dy = -CELL_PITCH;
    else if (e.key === "r" || e.key === "R" || e.code === "KeyR") {
      e.preventDefault();
      handleRotate(e.shiftKey ? -1 : 1);
      return;
    } else {
      return;
    }
    e.preventDefault();
    const res = nudgeItem(draft, selectedItem.code, dx, dy);
    if (res.reason !== "ok") {
      setHint({ text: reasonMessage(res.reason, language), error: true });
      return;
    }
    commitDraft(res.layout);
  }

  const doors = roomDoors(room);
  const openPath = deck ? openDeckPath(room, deck) : "";
  const ghostItem = drag?.ghost ? owned.find((i) => i.code === drag.ghost!.code) : undefined;
  const ghostBox =
    drag?.ghost && ghostItem ? footprint(ghostItem, drag.ghost.x, drag.ghost.y, drag.ghost.turn) : null;

  const selectedName = selectedItem ? itemLabel(selectedItem.key, language) : "";
  const selectedStatus =
    selectedItem && selectedPlacement
      ? selectedPlacement.hidden
        ? tr("На складе", language)
        : isHomePose(selectedItem, selectedPlacement)
          ? tr("Исходное положение", language)
          : tr("Перемещено", language)
      : "";

  const stageLabel = selectedName
    ? `${tr("План отсека", language)}: ${selectedName}`
    : tr("План отсека", language);

  return (
    <section className={styles.editor} aria-label={tr("Расстановка оборудования", language)}>
      <header className={styles.header}>
        <div className={styles.titleGroup}>
          <h2 className={styles.title}>{tr("Расстановка оборудования", language)}</h2>
          {dirty && <Badge>{tr("Есть несохранённые изменения", language)}</Badge>}
        </div>
        <div className={styles.roomPicker}>
          <Select
            value={String(currentRoomId)}
            options={roomOptions}
            onChange={(value) => {
              const id = Number(value);
              if (roomNameById.has(id)) setActiveRoomId(id);
            }}
            aria-label={tr("Выбор отсека", language)}
          />
        </div>
        <div className={styles.headerActions}>
          <Button onClick={handleReset} disabled={paused || saving || draft.items.length === 0}>
            <RotateCcw />
            {tr("Сбросить", language)}
          </Button>
          <Button variant="ghost" onClick={handleCancel} disabled={saving}>
            <X />
            {dirty ? tr("Отмена", language) : tr("Закрыть", language)}
          </Button>
          <Button variant="primary" onClick={handleSave} disabled={paused || saving}>
            <Save />
            {saving ? tr("Сохранение…", language) : tr("Сохранить", language)}
          </Button>
        </div>
      </header>

      {paused && <Notice error>{tr("Корабль на паузе. Редактирование временно недоступно.", language)}</Notice>}

      <div className={styles.body}>
        <CutFrame as="div" className={styles.planFrame}>
          <div className={styles.planTop}>
            <span className={styles.planName}>{roomNameById.get(room.id)}</span>
            <span className={styles.legend}>
              <span className={styles.legendItem}>
                <span className={`${styles.swatch} ${styles.swatchFree}`} aria-hidden="true" />
                {tr("Свободно", language)}
              </span>
              <span className={styles.legendItem}>
                <span className={`${styles.swatch} ${styles.swatchStatic}`} aria-hidden="true" />
                {tr("Статика", language)}
              </span>
              <span className={styles.legendItem}>
                <span className={`${styles.swatch} ${styles.swatchDoor}`} aria-hidden="true" />
                {tr("Проход", language)}
              </span>
            </span>
            <span className={styles.planMeta}>
              {room.w.toFixed(1)} × {room.d.toFixed(1)} m
            </span>
          </div>

          <div
            className={styles.stage}
            tabIndex={0}
            role="application"
            aria-label={stageLabel}
            onKeyDown={handleStageKeyDown}
          >
            <svg
              ref={svgRef}
              className={styles.svg}
              viewBox={`${vbX} ${vbY} ${vbW} ${vbH}`}
              preserveAspectRatio="xMidYMid meet"
            >
              <defs>
                <pattern id={`${uid}-grid`} width="1" height="1" patternUnits="userSpaceOnUse">
                  <path d="M 0.5 0 V 1 M 0 0.5 H 1" className={styles.gridLine} fill="none" />
                  <path d="M 1 0 L 0 0 0 1" className={styles.gridMajor} fill="none" />
                </pattern>
                <pattern
                  id={`${uid}-hatch`}
                  width="0.32"
                  height="0.32"
                  patternUnits="userSpaceOnUse"
                  patternTransform="rotate(45)"
                >
                  <line x1="0" y1="0" x2="0" y2="0.32" className={styles.hatchLine} />
                </pattern>
                <clipPath id={`${uid}-clip`}>
                  <rect x={roomLeft} y={roomTop} width={room.w} height={room.d} />
                </clipPath>
              </defs>

              <rect
                x={vbX}
                y={vbY}
                width={vbW}
                height={vbH}
                fill={`url(#${uid}-grid)`}
                className={styles.stageGrid}
              />

              <rect x={roomLeft} y={roomTop} width={room.w} height={room.d} className={styles.roomStatic} />
              <rect
                x={roomLeft}
                y={roomTop}
                width={room.w}
                height={room.d}
                fill={`url(#${uid}-hatch)`}
                className={styles.roomHatch}
              />

              {openPath && (
                <g aria-hidden="true">
                  <path d={openPath} fillRule="evenodd" className={styles.openDeck} />
                  <path d={openPath} fillRule="evenodd" fill={`url(#${uid}-grid)`} className={styles.openGrid} />
                </g>
              )}

              <g aria-label={tr("Проход", language)}>
                {doors.map((door, idx) => {
                  const ax = door.cx - door.tx * DOOR_HALF;
                  const ay = door.cy - door.ty * DOOR_HALF;
                  const bx = door.cx + door.tx * DOOR_HALF;
                  const by = door.cy + door.ty * DOOR_HALF;
                  const railHalf = DOOR_HALF - 0.02;
                  const cTipX = door.cx + door.nx * 0.22;
                  const cTipY = door.cy + door.ny * 0.22;
                  const cBaseX = door.cx + door.nx * 0.12;
                  const cBaseY = door.cy + door.ny * 0.12;
                  const cWing = 0.09;
                  return (
                    <g key={idx}>
                      <title>{tr("Проход", language)}</title>
                      <circle
                        cx={door.cx}
                        cy={door.cy}
                        r={DOOR_CLEARANCE}
                        clipPath={`url(#${uid}-clip)`}
                        className={styles.doorZone}
                      />
                      <line x1={ax} y1={ay} x2={bx} y2={by} className={styles.doorGap} />
                      <line
                        x1={door.cx - door.tx * railHalf + door.nx * DOOR_RAIL}
                        y1={door.cy - door.ty * railHalf + door.ny * DOOR_RAIL}
                        x2={door.cx + door.tx * railHalf + door.nx * DOOR_RAIL}
                        y2={door.cy + door.ty * railHalf + door.ny * DOOR_RAIL}
                        className={styles.doorRail}
                      />
                      <line
                        x1={door.cx - door.tx * railHalf - door.nx * DOOR_RAIL}
                        y1={door.cy - door.ty * railHalf - door.ny * DOOR_RAIL}
                        x2={door.cx + door.tx * railHalf - door.nx * DOOR_RAIL}
                        y2={door.cy + door.ty * railHalf - door.ny * DOOR_RAIL}
                        className={styles.doorRail}
                      />
                      <line
                        x1={ax - door.nx * DOOR_JAMB}
                        y1={ay - door.ny * DOOR_JAMB}
                        x2={ax + door.nx * DOOR_JAMB}
                        y2={ay + door.ny * DOOR_JAMB}
                        className={styles.doorJamb}
                      />
                      <line
                        x1={bx - door.nx * DOOR_JAMB}
                        y1={by - door.ny * DOOR_JAMB}
                        x2={bx + door.nx * DOOR_JAMB}
                        y2={by + door.ny * DOOR_JAMB}
                        className={styles.doorJamb}
                      />
                      <path
                        d={`M ${cBaseX - door.tx * cWing} ${cBaseY - door.ty * cWing} L ${cTipX} ${cTipY} L ${cBaseX + door.tx * cWing} ${cBaseY + door.ty * cWing}`}
                        className={styles.doorChevron}
                      />
                    </g>
                  );
                })}
              </g>

              {itemsInRoom.map(({ item, pose }) => {
                const selected = selectedItem?.code === item.code;
                const label = itemLabel(item.key, language);
                return (
                  <g
                    key={item.code}
                    tabIndex={0}
                    role="button"
                    aria-label={label}
                    aria-pressed={selected}
                    data-code={item.code}
                    data-selected={selected ? "true" : "false"}
                    className={paused ? styles.itemDisabled : styles.itemGroup}
                    transform={`translate(${pose.x} ${-pose.y}) rotate(${-pose.turn * 90})`}
                    onFocus={() => setSelectedCode(item.code)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault();
                        setSelectedCode(item.code);
                      }
                    }}
                    onPointerDown={(e) => handleItemPointerDown(item, pose, e)}
                    onPointerMove={(e) => handleItemPointerMove(item, e)}
                    onPointerUp={endDrag}
                    onPointerCancel={endDrag}
                  >
                    <title>{label}</title>
                    <EquipmentGlyph item={item} classes={GLYPH_CLASSES} />
                  </g>
                );
              })}

              {ghostBox && (
                <g aria-hidden="true">
                  <rect
                    x={ghostBox[0]}
                    y={-ghostBox[3]}
                    width={ghostBox[2] - ghostBox[0]}
                    height={ghostBox[3] - ghostBox[1]}
                    rx={0.07}
                    className={styles.ghostInvalid}
                  />
                  <line x1={ghostBox[0]} y1={-ghostBox[3]} x2={ghostBox[2]} y2={-ghostBox[1]} className={styles.ghostCross} />
                  <line x1={ghostBox[2]} y1={-ghostBox[3]} x2={ghostBox[0]} y2={-ghostBox[1]} className={styles.ghostCross} />
                </g>
              )}
            </svg>
          </div>

          <div className={styles.hintBar} role={hint?.error ? "alert" : "status"}>
            <span className={hint?.error ? styles.hintError : undefined}>
              {hint
                ? hint.text
                : itemsInRoom.length === 0
                  ? tr("В этом отсеке сейчас нет размещённого оборудования.", language)
                  : tr("Перетащите предмет, сдвиньте стрелками или нажмите R для поворота.", language)}
            </span>
          </div>
        </CutFrame>

        <aside className={styles.sidebar}>
          {selectedItem && selectedPlacement && (
            <CutFrame as="div" className={styles.panel}>
              <h3 className={styles.inspectorTitle}>{selectedName}</h3>
              <div className={styles.inspectorMeta}>
                <span>{selectedStatus}</span>
                <span>{selectedPlacement.hidden ? "—" : `${selectedPlacement.turn * 90}°`}</span>
              </div>
              {placedBy(selectedPlacement) && (
                <div className={styles.inspectorMeta}>
                  <Badge>{crewMark(placedBy(selectedPlacement)!, crew, language)}</Badge>
                </div>
              )}
              <div className={styles.controlsRow}>
                <Button onClick={() => handleRotate(1)} disabled={paused || Boolean(selectedPlacement.hidden)}>
                  <RotateCw />
                  {tr("Повернуть на 90°", language)}
                </Button>
                <Button onClick={handleStoreOrRecover} disabled={paused}>
                  {selectedPlacement.hidden ? <ArchiveRestore /> : <Archive />}
                  {selectedPlacement.hidden ? tr("Вернуть в отсек", language) : tr("Убрать на склад", language)}
                </Button>
              </div>
              <div className={styles.moveField}>
                <span>{tr("Перенести в отсек", language)}</span>
                <Select
                  value={String(selectedPlacement.hidden ? selectedItem.room : selectedPlacement.room)}
                  options={roomOptions}
                  onChange={handleTransferRoom}
                  disabled={paused || validRooms.length < 2}
                  aria-label={tr("Перенести в отсек", language)}
                />
              </div>
            </CutFrame>
          )}

          <CutFrame as="div" className={`${styles.panel} ${styles.galleryPanel}`}>
            <h3 className={styles.panelHeading}>{tr("Предметы на борту", language)}</h3>
            <div className={styles.gallery}>
              {owned.map((item) => {
                const pose = placement(draft, item);
                const selected = selectedItem?.code === item.code;
                const location = pose.hidden
                  ? tr("На складе", language)
                  : (roomNameById.get(pose.room) ?? `#${pose.room}`);
                return (
                  <button
                    key={item.code}
                    type="button"
                    className={styles.galleryItem}
                    aria-pressed={selected}
                    onClick={() => selectItem(item)}
                  >
                    <span>
                      <span className={styles.itemName}>{itemLabel(item.key, language)}</span>
                      <span className={styles.itemSub}>{location}</span>
                    </span>
                    {pose.hidden ? (
                      <Badge>{tr("На складе", language)}</Badge>
                    ) : placedBy(pose) ? (
                      <Badge>{crewMark(placedBy(pose)!, crew, language)}</Badge>
                    ) : !isHomePose(item, pose) ? (
                      <Badge>{tr("Перемещено", language)}</Badge>
                    ) : null}
                  </button>
                );
              })}
            </div>
          </CutFrame>
        </aside>
      </div>
    </section>
  );
}
