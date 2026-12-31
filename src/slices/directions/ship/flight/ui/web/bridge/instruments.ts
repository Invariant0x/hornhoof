import * as T from "three";
import { texture } from "#graphics";
export function instruments(deck: T.Group) {
  for (const i of [-1, 0, 1]) {
    const screen = texture(280, 196, (c) => {
      c.fillStyle = "#10191a";
      c.fillRect(0, 0, 280, 196);
      c.strokeStyle = "#293335";
      c.lineWidth = 1;
      for (let j = 0; j < 14; j++) {
        c.beginPath();
        c.moveTo(20 * j, 0);
        c.lineTo(20 * j, 196);
        c.stroke();
      }
      for (let j = 0; j < 10; j++) {
        c.beginPath();
        c.moveTo(0, 20 * j);
        c.lineTo(280, 20 * j);
        c.stroke();
      }
      c.strokeStyle = i === 1 ? "#d19353" : "#86968c";
      c.lineWidth = 4;
      c.beginPath();
      if (i === 0) {
        c.arc(140, 98, 76, 0, Math.PI * 2);
        c.moveTo(176, 98);
        c.arc(140, 98, 36, 0, Math.PI * 2);
        c.moveTo(140, 8);
        c.lineTo(140, 188);
        c.moveTo(53, 98);
        c.lineTo(227, 98);
      } else if (i > 0) {
        for (let j = 0; j < 16; j++)
          c.lineTo(16 + 16 * j, 150 - j * 6 + 24 * Math.sin(2 * j) + Math.cos(j) * 14);
      } else {
        for (let j = 0; j < 6; j++) {
          c.moveTo(24, 26 + j * 26);
          c.lineTo(176 + 75 * Math.cos(j), 26 + j * 26);
        }
      }
      c.stroke();
    });
    const m = new T.Mesh(new T.PlaneGeometry(0.988, 0.601), new T.MeshBasicMaterial({ map: screen }));
    const a = -Math.PI / 2 + i * 0.474;
    m.rotation.y = a;
    m.position.set(
      8.181 - 0.301 * Math.abs(i) - Math.sin(a) * 0.107,
      1.397,
      2.304 - i * 1.126 - Math.cos(a) * 0.107,
    );
    deck.add(m);
  }
}
