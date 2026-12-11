import { CX, CY, HUB, deptLayout } from '../../../apps/web/src/map-blocks';

// Keep paths in company coordinates. Changing the camera only changes the viewBox.
export function open({ host, departments, labels, signal, openAgent, onZoom }) {
  const ns = 'http://www.w3.org/2000/svg';
  function element(name, attrs, parent) {
    const node = document.createElementNS(ns, name);
    for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value);
    parent?.append(node);
    return node;
  }
  const svg = element('svg', { class: 'map-diagram', role: 'group', 'aria-label': labels.map }, host);
  const spots = deptLayout(departments.length);
  const width = Math.max(460, ...spots.map((p) => 2 * Math.max(CX - p.x, p.x + p.w - CX) + 64));
  const height = Math.max(300, ...spots.map((p) => 2 * Math.max(CY - p.y, p.y + p.h - CY) + 64));
  for (const { path } of spots)
    element('polyline', { points: path.map((p) => p.join(',')).join(' '), class: 'map-wire' }, svg);
  for (const [i, { x, y, w, h }] of spots.entries()) {
    element('path', { d: `M${x},${y}h${w - 12}l12,12v${h - 12}h-${w}z`, class: 'map-block' }, svg);
    element('path', { d: `M${x},${y + 12}v-12h22`, class: 'map-corner' }, svg);
    element('circle', { cx: x + (x < CX ? w : 0), cy: y + h / 2, r: 4, class: 'map-junction' }, svg);
    const card = element('foreignObject', { x: x + 12, y: y + 12, width: w - 24, height: h - 24 }, svg);
    const name = document.createElement('strong');
    name.textContent = departments[i];
    card.append(name);
    const note = element('text', { x: x + 14, y: y + h - 15, class: 'map-caption' }, svg);
    note.textContent = labels.noTasks;
  }
  const hub = element('g', { tabindex: 0, role: 'button', 'aria-label': labels.orchestrator, class: 'map-hub' }, svg);
  const face = element(
    'svg',
    { x: CX - HUB, y: CY - HUB, width: HUB * 2, height: HUB * 2, viewBox: '0 0 240 240' },
    hub,
  );
  element('circle', { cx: 120, cy: 120, r: 116, class: 'hub-face' }, face);
  element('circle', { cx: 120, cy: 120, r: 119, class: 'hub-ring' }, face);
  element('path', { d: 'M18 110a103 103 0 0 1 204 0', class: 'hub-gauge' }, face);
  element('circle', { cx: 120, cy: 120, r: 88, class: 'hub-inner' }, face);
  element('path', { d: 'M64 120h112', class: 'map-wire' }, face);
  element('path', { d: 'M103 103a17 17 0 0 1 34 0 M98 110h44', class: 'hub-logo' }, face);
  element('circle', { cx: 120, cy: 96, r: 4, class: 'hub-dot' }, face);
  const count = element('text', { x: 120, y: 158, 'text-anchor': 'middle', class: 'hub-total' }, face);
  count.textContent = '0/1';
  hub.onclick = openAgent;
  hub.onkeydown = (e) => {
    if (['Enter', ' '].includes(e.key)) {
      e.preventDefault();
      openAgent();
    }
  };
  let x = CX,
    y = CY,
    scale = 1,
    drag;
  const draw = () => {
    svg.setAttribute(
      'viewBox',
      [x - width / (2 * scale), y - height / (2 * scale), width / scale, height / scale].join(' '),
    );
    onZoom(scale);
  };
  const zoom = (factor) => {
    scale = Math.max(0.6, Math.min(6, scale * factor));
    draw();
  };
  svg.onpointerdown = (e) => {
    if (hub.contains(e.target)) return;
    drag = [e.clientX, e.clientY];
    svg.setPointerCapture(e.pointerId);
  };
  svg.onpointermove = (e) => {
    if (!drag) return;
    const unit = 1 / svg.getScreenCTM().a;
    x -= (e.clientX - drag[0]) * unit;
    y -= (e.clientY - drag[1]) * unit;
    drag = [e.clientX, e.clientY];
    draw();
  };
  svg.onlostpointercapture = () => {
    drag = null;
  };
  svg.addEventListener(
    'wheel',
    (e) => {
      e.preventDefault();
      zoom(e.deltaY < 0 ? 1.12 : 1 / 1.12);
    },
    { passive: false, signal },
  );
  draw();
  function translate(next) {
    svg.setAttribute('aria-label', next.labels.map);
    hub.setAttribute('aria-label', next.labels.orchestrator + ' ' + count.textContent);
    svg.querySelectorAll('foreignObject strong').forEach((node, i) => {
      node.textContent = next.departments[i];
    });
    for (const note of svg.querySelectorAll('.map-caption')) note.textContent = next.labels.noTasks;
  }
  return {
    translate,
    zoom,
    fit() {
      x = CX;
      y = CY;
      scale = 1;
      draw();
    },
    destroy() {
      svg.remove();
    },
  };
}
