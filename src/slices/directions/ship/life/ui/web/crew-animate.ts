// The per-frame performance of a crew member: which scene, which gesture, how the body follows.
import type { Seat } from "./seats";
import * as T from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";
import { texture } from "#graphics";
import type { Tools } from "./parts";
import { gripOffset } from "./items";
import { sleeping, type Motion } from "./watch";
import { idlePose, restInBed, sitDown } from "./gestures";
import { stations, type Role } from "./crew-stations";
import { helm, breakfast, eat, galley, workshop, gardening, repair } from "./crew-scenes";
import { rinsing } from "./counter";
import type { Actor } from "./crew";

const sides = [-1, 1] as const;
const { sin, cos, PI } = Math;
const clamp = T.MathUtils.clamp;
const blend = T.MathUtils.lerp;
const smooth = T.MathUtils.smoothstep;

const turn = (from: number, to: number, k: number) =>
  from + k * Math.atan2(sin(to - from), cos(to - from));
export function slateDisplay() {
  return texture(114, 196, (c) => {
    c.translate(114, 0);
    c.rotate(Math.PI * 0.5);
    c.fillStyle = "#102934";
    c.fillRect(0, 0, 196, 114);
    c.fillStyle = "#376579";
    c.fillRect(0, 0, 196, 17);
    c.fillStyle = "#97e6ff";
    c.fillRect(8, 6, 51, 5);
    for (let i = 0; i < 4; i++) {
      c.fillRect(153 + 9 * i, 6, 4, 5);
      c.fillStyle = "#235266";
      c.fillRect(10, 30 + 14 * i, 112, 1);
      c.fillStyle = "#87cede";
      c.fillRect(133, 30 + 14 * i, 24 + 7 * i, 4);
    }
    c.strokeStyle = "#7eeedf";
    c.lineWidth = 3;
    c.beginPath();
    for (let i = 0; i < 20; i++) c.lineTo(9 + i * 5.7, 69 - i * 1.68 + 7 * sin(i * 1.46));
    c.stroke();
    c.fillStyle = "#d4aa6b";
    c.fillRect(10, 91, 34, 8);
    c.fillStyle = "#6396ae";
    c.fillRect(50, 91, 87, 8);
    c.fillRect(142, 91, 39, 8);
  });
}
export const isCup = (kind?: string) => kind === "mug" || kind === "flask";
export const isReader = (kind?: string) => kind === "book" || kind === "tablet";
function serves(chair: Seat, motion: Motion) {
  if (chair.kind !== "table") return false;
  if (!chair.starter01) return !motion.lifeDriven || motion.meal || isCup(motion.carry);
  // The compact table has no decorative meal. Animate only the item in hand.
  if (!motion.lifeDriven) return false;
  return motion.meal ? motion.carry === "bowl" || motion.carry === "plate" : isCup(motion.carry);
}

export function animate(p: Actor, t: Tools, role: Role, display: T.Texture) {
  const station = stations[role];
  const pilot = helm(p),
    sip = breakfast(p),
    dine = eat(p);
  const job =
    role === "mira"
      ? pilot
      : role === "cook"
        ? galley(p)
        : role === "engineer"
          ? workshop(p)
          : role === "tech"
            ? repair(p, t)
            : role === "botanist"
              ? gardening(p)
              : null;
  // A single slate follows hands at expansion posts where there is no
  // dedicated console. Its display stays dark as soon as the task stops.
  const slate = new T.Mesh(
    new RoundedBoxGeometry(0.22, 0.025, 0.361, 2, 0.008),
    new T.MeshStandardMaterial({ color: 0x21353f }),
  );
  const screen = new T.Mesh(new T.PlaneGeometry(0.19, 0.327), new T.MeshBasicMaterial({ map: display }));
  screen.rotation.x = -PI / 2;
  screen.position.y = 0.014;
  slate.name = "work-slate";
  slate.add(screen);
  p.base.add(slate);
  function tablet(time: number, k: number, sitting: boolean, working: boolean) {
    const wave = sin(time * 2.3);
    const y = sitting ? (1.108 - p.base.position.y) / p.scale : 1.173;
    const review = 0.5 + 0.5 * cos(time * 0.923);
    const angle = sitting ? 0.418 + 0.052 * review : 0.28;
    slate.visible = k > 0.68;
    slate.scale.setScalar(Math.max(0.001, smooth(k, 0.68, 0.97)));
    screen.material.color.setHex(working ? 0xffffff : 0xc9b291);
    slate.rotation.z = angle;
    slate.position.set(0.364, y, 0.017);
    if (!sitting) p.stance(0.925);
    p.pose(
      time,
      0.109 + 0.033 * review,
      (sitting ? 0.436 : 0.527) + 0.041 * wave,
      0.112 * cos(time * 0.861),
      0.039 * sin(time * 0.718),
    );
    for (const side of sides)
      p.plant(side, sitting ? 0.364 + 0.041 * side : 0.037 * side, 0.1, 0.119 * side);
    p.grip(-1, 0.348, y - 0.018, -0.152, 0.043, -0.08, -0.519);
    const tap = 0.041 * wave;
    p.grip(
      1,
      0.306 + tap * cos(angle),
      y + 0.066 + tap * sin(angle) + 0.023 * (1 + cos(time * 4.371)),
      0.076 + 0.051 * sin(0.932 * time),
      -0.303,
      0.328,
      0.551,
    );
  }
  function typeAt(time: number, reach: number) {
    const glance = sin(time * 0.593);
    const read = smooth(cos(time * 0.717), 0.36, 0.81);
    const low = (1.026 - p.base.position.y) / p.scale;
    p.pose(
      time,
      0.181 + 0.041 * glance - 0.059 * read,
      0.169 - 0.193 * read + 0.052 * sin(time * 1.451),
      0.231 * glance,
      0.076 * glance,
    );
    for (const side of sides) {
      p.plant(side, 0.371 + side * 0.041, 0.1, side * 0.126);
      // Rest wrists near the keyboard while each hand depresses a key
      // independently. Centre the hands on the keys rather than the stool.
      const stroke =
        1 - (1 - read) * Math.max(0, sin(time * (side === 1 ? 8.28 : 10.17) + side * 2.03)) ** 4;
      p.grip(
        side,
        (reach - 0.061 + 0.031 * sin(time * 1.567 + side)) / p.scale,
        low + 0.017 * stroke,
        -0.061 + 0.164 * side + 0.034 * cos(time * 1.226 + side),
        -0.109 + 0.126 * stroke,
        side * 0.14,
        side * 0.161,
      );
    }
  }
  // A tablet may be put down without changing location. Fade between the
  // previous grip and relaxed arms with simulation time, including on pause.
  let previousSite = "",
    lastClock = -1,
    raised = 0;
  const perform = (s: Motion, clock: number, talk: boolean, chair?: Seat) => {
    const time = clock + station.height * 3.65 + station.x * 1.73 + 14 + Math.floor(s.slot / 6) * 17.83;
    p.base.visible = true;
    slate.visible = false;
    p.item.scale.setScalar(0.00001);
    p.item.visible = false;
    p.tea.scale.setScalar(0.00001);
    p.brew.scale.setScalar(0.00001);
    p.bowl.scale.setScalar(0.00001);
    p.spoon.scale.setScalar(0.00001);
    p.contact.visible = true;
    const reading = isReader(s.carry) && s.lifeDriven && (!s.chore || s.chore.kind === "use");
    const useTablet = Boolean(reading || s.assigned || (s.site === "books" && !s.onDuty));
    const dt = clock - lastClock;
    if (s.site !== previousSite || dt < 0 || lastClock < 0) raised = Number(useTablet);
    else raised = clamp(raised + ((useTablet ? 1 : -1) * dt) / 0.61, 0, 1);
    previousSite = s.site;
    lastClock = clock;
    if (sleeping(s.site)) {
      restInBed(p, s, time);
      return;
    }
    const k = s.settled;
    if (chair) {
      sitDown(p, s, chair, time, (amount) => {
        if (s.lifeDriven && isReader(s.carry) && !s.meal) tablet(time, amount, true, false);
        else if (chair.kind === "pilot" && chair.starter01) pilot(clock, talk, true);
        else if (chair.kind === "pilot" && chair.relocated && s.onDuty) tablet(time, amount, true, true);
        else if (chair.kind === "pilot" && role === "mira" && s.onDuty && job) job(clock, talk);
        else if (chair.keyboard && (s.desk || s.assigned)) typeAt(time, chair.keyboard);
        else if (s.desk || s.assigned) tablet(time, amount, true, true);
        else if (serves(chair, s)) {
          const visible = 0.00001 + smooth(amount, 0.48, 0.938) * 0.99999;
          if (s.meal) {
            p.bowl.scale.setScalar(visible);
            p.spoon.scale.setScalar(visible);
            const base = chair.starter01 ? -gripOffset[s.carry === "plate" ? "plate" : "bowl"]! : undefined;
            dine(time, chair, base);
          } else {
            p.tea.scale.setScalar(visible);
            sip(time, chair);
          }
        } else {
          p.pose(time, 0.093, 0.087, 0.38 + 0.22 * sin(time * 0.715));
          for (const side of sides) {
            p.plant(side, 0.412, 0.1, 0.144 * side);
            p.grip(side, 0.297, 0.822, 0.116 * side, -0.123, 0.148 * side, 0.78 * side);
          }
        }
      });
      return;
    }
    const onPost =
      s.site === "tech" ||
      s.site === "engineer" ||
      s.site === "range" ||
      s.site === "kettle" ||
      s.site === "garden" ||
      s.site === "leaves";
    const stretch = smooth(k, 0.021, 0.907);
    p.base.rotation.set(0, turn(s.yaw, onPost ? station.yaw : s.yaw, stretch), 0, "YXZ");
    p.base.position.set(s.x, s.floor === 0 ? 0 : blend(s.floor, 0.043, k), s.z);
    if (s.chore && s.lifeDriven && !reading && k > 0.5) {
      // Hands work on the surface in front: scrubbing, filling, setting down.
      idlePose(p, s, time);
      if (rinsing(s.chore)) return; // Solved with the item in handling.
      const top = (s.chore.top - p.base.position.y) / p.scale;
      const busy = 0.4 * sin(time * 1.3);
      const open = s.chore.kind === "open";
      const offer = s.chore.kind === "give" || s.chore.kind === "take";
      if (offer) {
        // Both hands out in front at chest height: one holds the cup out, the other takes it.
        p.pose(time, 0.1, 0.12, 0.05 * sin(time * 0.9), 0);
        for (const side of sides) {
          p.plant(side, 0.065 * side, 0.1, side * 0.112);
          p.grip(side, 0.58 / p.scale, top, 0.09 * side, -0.35, 0.1 * side, 0.4 * side);
        }
        p.remember();
        return;
      }
      // A low cupboard door or drawer: bend towards it and reach forward.
      p.pose(time, (open ? 0.42 : 0.19) + 0.04 * busy, open ? 0.2 : 0.3, 0.1 * sin(time * 0.7), 0.03 * busy);
      for (const side of sides) {
        p.plant(side, 0.065 * side, 0.1, side * 0.112);
        p.grip(
          side,
          ((open ? 0.55 : 0.5) + 0.03 * side * busy) / p.scale,
          open ? top : top + 0.1,
          0.13 * side + 0.03 * busy * side,
          -0.35,
          0.1 * side,
          0.4 * side,
        );
      }
      p.remember();
      return;
    }
    if (raised > 0) {
      const mix = k * smooth(raised, 0, 1);
      if (mix < 1) {
        idlePose(p, s, time);
        p.remember();
      }
      tablet(time, mix, false, s.site !== "books");
      if (mix < 1) p.soften(mix);
      return;
    }
    if (k < 1 || !onPost) {
      idlePose(p, s, time);
      if (k > 0) p.remember();
    }
    if (!k || !onPost) return;
    p.stance(p.level);
    if (s.onDuty && job && (s.working || s.finishing || k < 1)) {
      p.item.visible = k > 0.872;
      p.item.scale.setScalar(0.00001 + smooth(k, 0.61, 0.943) * 0.99999);
      job(
        clock,
        role === "botanist" ? s.site === "garden" : role === "cook" ? s.site === "range" : talk,
      );
    } else if (s.site === "tech") {
      p.pose(time, 0.21, 0.115, 0.29 * sin(time * 0.913));
      for (const side of sides) {
        p.plant(side, -0.084, 0.216, side * 0.143, -1.36, 0, true);
        p.grip(side, 0.314, 0.375, 0.138 * side, -0.51, 0.12 * side, 0.85 * side);
      }
    } else idlePose(p, s, time);
    if (k < 1) p.soften(k);
  };
  return Object.assign(perform, { slate });
}
