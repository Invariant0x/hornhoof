import * as T from "three";

export type V = [number, number, number];
export type XY = [number, number];
export const plus = (a: V, b: V): V => [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
export const sub = (a: V, b: V): V => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
export const times = (v: V, k: number): V => [v[0] * k, v[1] * k, v[2] * k];
export const cross = (a: V, b: V): V => [
  a[1] * b[2] - a[2] * b[1],
  a[2] * b[0] - a[0] * b[2],
  a[0] * b[1] - a[1] * b[0],
];
const norm = (a: V) => Math.hypot(...a);
const normalize = (a: V): V => times(a, 1 / (norm(a) || 1));
export const mix = (a: V, b: V, t: number): V => plus(a, times(sub(b, a), t));
export const tau = Math.PI * 2;
export const night = 0x202b36,
  iron = 0x364352,
  slate = 0x53606b,
  plate = 0x6d7780,
  brass = 0xc28a4f,
  ochre = 0xc87b32,
  neon = 0xb7eaff,
  copper = 0x89552c;
export const metal = 0,
  luminous = 1,
  cell = 3;
const shades = new Map<number, T.Color>();
function colour(n: number) {
  let c = shades.get(n);
  if (!c) {
    c = new T.Color(n);
    shades.set(n, c);
  }
  return c;
}

// All solar cells in a hinged leaf are batched. Vertices stay in the same coordinate
// system as the Blender plans until the final XYZ -> XZ(-Y) conversion.
export class Sections {
  private positions: number[] = [];
  private normals: number[] = [];
  private attributes: number[] = [];
  private tex: number[] = [];
  private indices: number[] = [];
  face(p: V[], color: number, kind = metal, ao = 1, uv?: XY[]) {
    if (p.length < 3) return;
    const n = normalize(cross(sub(p[1]!, p[0]!), sub(p.at(-1)!, p[0]!)));
    if (!norm(n)) return;
    const base = this.positions.length / 3;
    const c = colour(color);
    for (let i = 0; i < p.length; i++) {
      const v = p[i]!;
      this.positions.push(v[0], v[2], -v[1]);
      this.normals.push(n[0], n[2], -n[1]);
      this.attributes.push(c.r * ao, c.g * ao, c.b * ao, kind);
      this.tex.push(uv?.[i]?.[0] ?? (i === 1 || i === 2 ? 1 : 0), uv?.[i]?.[1] ?? (i >= 2 ? 1 : 0));
      if (i >= 2) this.indices.push(base, base + i - 1, base + i);
    }
  }
  bridge(a: V[], b: V[], color: number, kind = metal, ao = 1) {
    for (let i = 0; i < a.length; i++) {
      const j = (i + 1) % a.length;
      this.face([a[i]!, a[j]!, b[j]!, b[i]!], color, kind, ao);
    }
  }
  // Pressed plate with a recessed side and a lighter rolled lip.
  extrude(path: V[], delta: V, color: number, edge = 0.04, kind = metal, side = iron) {
    const top = path.map((v) => plus(v, delta));
    const height = norm(delta);
    if (height > 0.0001) {
      this.face(path.slice().reverse(), side, metal, 0.8);
      const width = Math.min(height * 0.54, edge);
      const shoulder = path.map((v) => plus(v, times(delta, 1 - width / height)));
      this.bridge(path, shoulder, side, metal, 0.9);
      if (width > 0.0001) {
        const mid = times(top.reduce(plus), 1 / top.length);
        const inset = top.map((v) =>
          mix(v, mid, Math.min(0.26, (width * 1.47) / Math.max(0.001, norm(sub(mid, v))))),
        );
        this.bridge(shoulder, inset, color, metal, 1.22);
        this.face(inset, color, kind);
        return;
      }
    }
    this.face(top, color, kind);
  }
  plate(q: XY[], base: number, h: number, colour: number, edge = 0.036, kind = metal, side = iron) {
    this.extrude(
      q.map(([x, y]) => [x, y, base]),
      [0, 0, h],
      colour,
      edge,
      kind,
      side,
    );
  }
  box(
    x: number,
    y: number,
    z: number,
    w: number,
    d: number,
    h: number,
    color: number,
    cut = 0,
    kind = metal,
  ) {
    const a = w / 2,
      b = d / 2,
      c = Math.min(cut, a * 0.82, b * 0.82);
    const profile: XY[] =
      c > 0
        ? [
            [-a + c, -b],
            [a - c, -b],
            [a, -b + c],
            [a, b - c],
            [a - c, b],
            [-a + c, b],
            [-a, b - c],
            [-a, -b + c],
          ]
        : [
            [-a, -b],
            [a, -b],
            [a, b],
            [-a, b],
          ];
    this.plate(
      profile.map(([u, v]) => [x + u, y + v]),
      z - h / 2,
      h,
      color,
      Math.min(cut * 0.56, h * 0.34),
      kind,
      kind === luminous ? color : night,
    );
  }
  beam(a: V, b: V, width: number, depth: number, color: number, kind = metal) {
    const axis = normalize(sub(b, a));
    const i = times(normalize(cross(axis, Math.abs(axis[2]) > 0.94 ? [0, 1, 0] : [0, 0, 1])), width / 2);
    const j = times(normalize(cross(axis, i)), depth / 2);
    const profile = [sub(sub(a, i), j), sub(plus(a, i), j), plus(plus(a, i), j), plus(sub(a, i), j)];
    this.extrude(profile, sub(b, a), color, 0, kind, color);
  }
  turn(o: V, axis: V, rings: XY[], color: number, segments = 24, kind = metal, seal = false) {
    const n = normalize(axis);
    const s = normalize(cross(n, Math.abs(n[2]) > 0.95 ? [0, 1, 0] : [0, 0, 1]));
    const t = cross(n, s);
    let prev: V[] = [];
    for (let j = 0; j < rings.length; j++) {
      const [u, r] = rings[j]!,
        center = plus(o, times(n, u));
      const q: V[] = [];
      for (let i = 0; i < segments; i++) {
        const a = (tau * i) / segments;
        q.push(plus(center, plus(times(s, r * Math.cos(a)), times(t, r * Math.sin(a)))));
      }
      if (!j && seal) this.face(q.slice().reverse(), color, kind);
      if (j) this.bridge(prev, q, color, kind);
      prev = q;
    }
    if (seal) this.face(prev, color, kind);
  }
  tube(a: V, b: V, r: number, color: number, steps = 8, kind = metal) {
    const n = sub(b, a);
    this.turn(
      a,
      n,
      [
        [0, r],
        [norm(n), r],
      ],
      color,
      steps,
      kind,
      true,
    );
  }
  finish() {
    const g = new T.BufferGeometry();
    g.setAttribute("position", new T.Float32BufferAttribute(this.positions, 3));
    g.setAttribute("normal", new T.Float32BufferAttribute(this.normals, 3));
    g.setAttribute("finish", new T.Float32BufferAttribute(this.attributes, 4));
    g.setAttribute("uv", new T.Float32BufferAttribute(this.tex, 2));
    g.setIndex(this.indices);
    g.computeBoundingSphere();
    return g;
  }
}

export function solarMaterial(map: T.Texture) {
  return new T.ShaderMaterial({
    side: T.DoubleSide,
    uniforms: { grain: { value: map }, time: { value: 0 } },
    vertexShader: `
      varying vec3 p,n,eye;
      varying vec4 coat;
      varying vec2 tile;
      attribute vec4 finish;
      void main(){
        mat4 local=modelMatrix;
        #ifdef USE_INSTANCING
          local*=instanceMatrix;
        #endif
        vec4 world=local*vec4(position,1.);
        vec4 v=viewMatrix*world;
        gl_Position=projectionMatrix*v;
        p=position;
        n=normalize(mat3(local)*normal);
        eye=cameraPosition-world.xyz;
        coat=finish;
        tile=uv;
      }
    `,
    fragmentShader: `
      uniform sampler2D grain;
      uniform float time;
      varying vec3 p,n,eye;
      varying vec4 coat;
      varying vec2 tile;
      float line(float coord,float w){
        float a=max(fwidth(coord),.0001);
        return (1.-smoothstep(w-a*.49,w+a*.49,abs(fract(coord+.5)-.5)))*(1.-smoothstep(.42,1.3,a));
      }
      void main(){
        vec3 v=normalize(eye);
        vec3 normal=normalize(n)*(gl_FrontFacing?1.:-1.);
        vec3 light=normalize(vec3(.47,.79,-.63));
        vec3 light2=normalize(vec3(-.53,.35,.78));
        vec3 warm=vec3(1.,.88,.74),cool=vec3(.52,.76,1.);
        float ndl=max(0.,dot(normal,light));
        float ndk=max(0.,dot(normal,light2));
        float rim=pow(1.-abs(dot(v,normal)),3.);
        float fresnel=clamp(rim,0.,1.);
        vec3 sky=reflect(-v,normal);
        vec3 ambient=vec3(.137,.16,.201)*(.88+.17*normal.y);
        vec3 reflected=cool*(.14+.3*fresnel)*smoothstep(.16,.87,sky.y);
        vec3 lobe=warm*pow(max(0.,dot(sky,light)),43.)+cool*.48*pow(max(0.,dot(sky,light2)),23.);
        float gray=dot(coat.rgb,vec3(.285,.61,.105));
        vec3 base=coat.rgb;
        float tint=smoothstep(.07,.31,base.r-base.b);
        base=mix(mix(base,vec3(gray)*vec3(1.012,.95,.916),.86),base,tint);
        vec3 c=base*(ambient+warm*ndl*.762+cool*ndk*.214);
        float id=coat.a;
        if(id>.5&&id<1.5){
          c=coat.rgb*(1.28+.034*sin(time*1.62+p.x));
        }else if(id>2.5&&id<3.5){
          vec2 t=tile*vec2(7.,6.);
          vec2 bar=tile*vec2(2.,1.);
          float trace=max(line(t.x,.036),line(t.y,.035));
          float grid=max(line(bar.x,.013),line(bar.y,.025));
          vec3 film=mix(vec3(.013,.033,.089),vec3(.026,.056,.131),.46+.29*sin(7.*tile.y+4.*tile.x)+.15*sky.y);
          c=film*(.82+ndl*.38)+vec3(.016,.037,.086)*line(t.y*5.,.065)+vec3(.056,.068,.115)*trace;
          c=mix(c,vec3(.171,.113,.073),grid*.75)+lobe*.116+reflected*.068;
        }else{
          vec4 a=texture2D(grain,p.xz/2.6);
          c*=.75+.25*(a.a-.5);
          c+=reflected*.034+lobe*.055;
        }
        gl_FragColor=vec4(c,1.);
        #include <colorspace_fragment>
      }
    `,
  });
}
