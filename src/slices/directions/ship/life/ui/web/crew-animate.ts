// The per-frame performance of a crew member: which scene, which gesture, how the body follows.
import type { Seat } from "./seats";
import * as T from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";
import { texture } from "#graphics";
import type { Motion } from "./motion";
import type { Pose as FigurePose } from "./figure";
import { idlePose, restInBed, sitDown, sitFloor, lieFloor, crouch, lean } from "./gestures";
import { helm, breakfast } from "./crew-scenes";
import type { Actor } from "./crew";

const sides = [-1, 1] as const;
const { sin, cos, PI } = Math;
const clamp = T.MathUtils.clamp;
const blend = T.MathUtils.lerp;
const smooth = T.MathUtils.smoothstep;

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
export function animate(p: Actor, display: T.Texture) {
  const pilot = helm(p),
    sip = breakfast(p);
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
  let previous: unknown,
    lastClock = -1,
    raised = 0;
  function atChair(s: Motion, chair: Seat, clock: number, time: number, amount: number) {
    if (isReader(s.carry)) tablet(time, amount, true, false);
    else if (chair.kind === "pilot" && s.working)
      if (chair.relocated) tablet(time, amount, true, true);
      else pilot(clock, false, chair.starter01);
    else if (chair.keyboard && s.working) typeAt(time, chair.keyboard);
    else if (s.working) tablet(time, amount, true, true);
    else if (chair.service && isCup(s.carry)) {
      p.tea.scale.setScalar(0.00001 + smooth(amount, 0.48, 0.938) * 0.99999);
      sip(time, chair);
    } else {
      p.pose(time, 0.093, 0.087, 0.38 + 0.22 * sin(time * 0.715));
      for (const side of sides) {
        p.plant(side, 0.412, 0.1, 0.144 * side);
        p.grip(side, 0.297, 0.822, 0.116 * side, -0.123, 0.148 * side, 0.78 * side);
      }
    }
  }
  // Hands busy on a surface in front, or held out to somebody.
  function reach(s: Motion, time: number) {
    const { open } = s.chore!;
    const top = (s.chore!.top - p.base.position.y) / p.scale;
    const busy = 0.4 * sin(time * 1.3);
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
  }
  const perform = (s: Motion, pose: FigurePose, clock: number) => {
    const time = clock + 14 + (p.look.seed % 31) * 1.73;
    p.base.visible = true;
    slate.visible = false;
    p.tea.scale.setScalar(0.00001);
    p.brew.scale.setScalar(0.00001);
    p.contact.visible = true;
    const reading = isReader(s.carry) && !s.chore;
    const useTablet = reading || (s.working && !s.seat);
    const dt = clock - lastClock;
    if (s.seat !== previous || dt < 0 || lastClock < 0) raised = Number(useTablet);
    else raised = clamp(raised + ((useTablet ? 1 : -1) * dt) / 0.61, 0, 1);
    previous = s.seat;
    lastClock = clock;
    if (s.bed) {
      restInBed(p, s, time);
      return;
    }
    const k = s.settled;
    const chair = s.seat;
    if (chair) {
      sitDown(p, s, chair, time, (amount) => atChair(s, chair, clock, time, amount));
      return;
    }
    p.base.rotation.set(0, s.yaw, 0, "YXZ");
    p.base.position.set(s.x, s.floor === 0 ? 0 : blend(s.floor, 0.043, k), s.z);
    if (pose === "sit-floor") return sitFloor(p, time);
    if (pose === "lie-floor") return lieFloor(p, time);
    if (pose === "crouch") return crouch(p, time);
    if (pose === "lean") return lean(p, time);
    if (s.chore) {
      idlePose(p, s, time);
      reach(s, time);
      return;
    }
    if (raised > 0) {
      const mix = smooth(raised, 0, 1);
      if (mix < 1) {
        idlePose(p, s, time);
        p.remember();
      }
      tablet(time, mix, false, s.working);
      if (mix < 1) p.soften(mix);
      return;
    }
    idlePose(p, s, time);
  };
  return Object.assign(perform, { slate });
}
