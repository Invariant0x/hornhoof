import * as T from "three";
import type { Pilot, Yard } from "../orbit";
import { film } from "../pilot/film";
import { berthFocus } from "../pilot/departure";
import { bearing } from "../space";
import { fit, type Equipment } from "./profile";

type Lens = {
  width: number;
  height: number;
  angle: number;
  tilt: number;
  zoom: number;
  deployment: number;
  offset: T.Vector3;
  departure?: number;
};

function viewport(width: number, height: number, yard?: Yard) {
  const aspect = width / height;
  const mobile = (width < 700 || aspect < .81) && height > 500;
  const wide = height <= 500 && width >= 560 && width < 1050;
  const work = wide || !yard?.busy ? 0 : Math.min(.074, 46 / height);
  const vertical = (mobile ? .102 : wide ? .067 : .03) + work -
    (yard?.selection?.current ? (mobile ? .052 : .043) : 0);
  const horizontal = wide ? width * (width < 725 ? .138 : .07) : 0;
  const margin = 1 + work * (mobile ? 3.45 : 2.84) + (yard?.selection ? .12 : 0);
  return { aspect, wide, mobile, horizontal, vertical, margin };
}

// Keep orbit, pan and zoom anchored on the active ship. Only the off-axis
// framing shifts during departure, leaving the ship's scale and sockets intact.
export function aimCamera(
  camera: T.PerspectiveCamera, eye: T.Vector3, center: T.Vector3,
  frame: Equipment, state: Pick<Pilot, "closeup" | "yard">, lens: Lens,
) {
  const { width, height, angle, tilt, zoom, offset, deployment, departure } = lens;
  const view = viewport(width, height, state.yard);
  const { range, span, cx, offsetX, offsetY } = fit(frame, angle, tilt, view.aspect, deployment, view.mobile, view.wide);
  const focus = state.closeup ? 0 : berthFocus(departure, Math.cos(angle) * Math.cos(tilt), zoom);
  const margin = T.MathUtils.lerp(1, view.mobile ? film.berth.portrait : film.berth.desktop, focus);
  camera.fov = (2 * Math.atan(span * view.margin * margin * .5 / range) * 180) / Math.PI;
  camera.zoom = zoom;
  if (state.closeup) center.set(4.83, 1.12, 1.72);
  else center.set(cx, .671, -frame.centre);
  center.add(offset);
  eye.copy(bearing(angle, tilt)).multiplyScalar(range);
  camera.position.copy(eye).add(center);
  camera.lookAt(center);
  const extent = Math.hypot(frame.length * .5, frame.maxSpan) + Math.max(6, offset.length() + 2);
  camera.near = Math.max(1, range - extent);
  camera.far = range + extent;
  const x = state.closeup ? 0 : offsetX - focus * (view.mobile ? .006 : film.berth.shiftX);
  const y = state.closeup ? 0 : offsetY - focus * film.berth.shiftY;
  camera.setViewOffset(width, height, height * x + view.horizontal, height * (view.vertical + y), width, height);
  return view.aspect;
}
