import * as T from "three";
import { deckLight } from "./shade";

export type View = { x: number; z: number; opening: number };

// A tile one metre across. The channels carry brushed grain, smooth rolled-steel
// variation and a crisp pressed rib profile with its signed normal slope.
// Generate once, then use filtered mip levels so tread never sparkles at orbital scale.
function milledSteel() {
  const side = 512,
    pixels = new Uint8Array(4 * side * side);
  let seed = 7913;
  const random = () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296 - 0.5;
  const byte = (v: number) => Math.max(0, Math.min(255, Math.round(v)));
  const fields = [8, 32, 128].map((n) => {
    const heights = Float32Array.from({ length: n * n }, random);
    const read = (x: number, y: number) => heights[(x % n) + (y % n) * n]!;
    return (x: number, y: number) => {
      const u = (x * n) / side,
        v = (y * n) / side;
      const i = Math.floor(u),
        j = Math.floor(v);
      const fu = u - i,
        fv = v - j;
      // Smooth Hermite interpolation avoids bilinear grid creases on large hull plates.
      const s = fu * fu * (3 - 2 * fu),
        t = fv * fv * (3 - 2 * fv);
      return (
        ((1 - s) * read(i, j) + s * read(i + 1, j)) * (1 - t) +
        ((1 - s) * read(i, j + 1) + s * read(i + 1, j + 1)) * t
      );
    };
  });
  // Crisp industrial deck tread: deep drainage channels, steep machined shoulders, flat crown.
  const grooves = [0, 14, 68, 138, 186, 194, 190, 188, 188, 188, 190, 194, 184, 132, 58, 12];
  for (let y = 0; y < side; y++) {
    let scratch = random() * 0.4;
    for (let x = 0; x < side; x++) {
      const i = 4 * (y * side + x);
      scratch = Math.max(-0.65, Math.min(0.65, scratch * 0.94 + random() * 0.14));
      const fine = fields[2]!(x, y);
      pixels[i] = byte(128 + 68 * random() + 92 * scratch + 28 * fine);
      pixels[i + 1] = byte(128 + 94 * fields[0]!(x, y) + 92 * fields[1]!(x, y) + 46 * fine);
      pixels[i + 2] = grooves[y % 16]!;
      pixels[i + 3] = byte(128 + 0.64 * (grooves[(y + 1) % 16]! - grooves[(y + 15) % 16]!));
    }
  }
  const texture = new T.DataTexture(pixels, side, side);
  texture.wrapS = texture.wrapT = T.RepeatWrapping;
  texture.magFilter = T.LinearFilter;
  texture.minFilter = T.LinearMipmapLinearFilter;
  texture.generateMipmaps = true;
  texture.anisotropy = 8;
  texture.needsUpdate = true;
  return texture;
}

const vertex = /* glsl */ `
  attribute float finish;
  flat varying float kind;
  varying vec3 P, N, eye, paint;
  varying vec3 vPoint, vEdge, vLocalN;
  uniform vec3 view;
  #ifdef PASSAGE
    attribute vec4 tunnel;
    attribute vec2 span;
    varying vec4 corridor;
  #else
    varying float cutHeight;
  #endif
  void main(){
    vec3 dims = vec3(length(instanceMatrix[0].xyz), length(instanceMatrix[1].xyz), length(instanceMatrix[2].xyz));
    vec3 safeDims = max(dims, vec3(.0001));
    vPoint = position * dims;
    vEdge = .5 * dims;
    vLocalN = normalize(normal / safeDims);
    P = (instanceMatrix * vec4(position,1.)).xyz;
    vec3 n = mat3(instanceMatrix) * (normal / (safeDims * safeDims));
    N = normalize(n);
    kind = finish;
    paint = instanceColor;
    #ifdef USE_COLOR
      paint *= color;
    #endif
    #ifdef PASSAGE
      vec2 rel = P.xz - tunnel.xy;
      float u = dot(rel,tunnel.zw);
      float v = dot(rel,vec2(tunnel.w,-tunnel.z));
      vec2 delta = view.xy - tunnel.xy;
      float facing = dot(delta, tunnel.zw) / max(.001,length(delta));
      float cut = 2.42;
      if (abs(span.y) == 1.) {
        // Only the nearer wall recedes. At a view along the centreline
        // both stay intact up to the chamfer shoulder.
        cut -= view.z * (.084 + 1.755 * smoothstep(.001,.34,span.y*facing));
        if (finish == 4.) {
          // Near-wall machined cut cap rides along the vertical cut line;
          // hide it when the wall stands full height into its roof chamfer.
          P.y = cut > 2.02 ? -100. : cut + vPoint.y;
        }
      }
      corridor = vec4(u,v,span.x,span.y == 2. ? -1. : cut);
    #else
      cutHeight = 6.;
      if (kind==8. || kind==11. || kind==12.) {
        vec2 axis = normalize(instanceMatrix[2].xz);
        axis *= sign(dot(axis,instanceMatrix[3].xz));
        float face = dot(view.xy,axis) / max(.001,length(view.xy));
        cutHeight = 2.63 - 2.04 * view.z * smoothstep(.01,.38,face);
      }
    #endif
    vec4 mv = modelViewMatrix * vec4(P,1.);
    eye = -mv.xyz;
    gl_Position = projectionMatrix * mv;
  }
`;

const fragment = /* glsl */ `
  varying vec3 P,N,eye,paint;
  varying vec3 vPoint,vEdge,vLocalN;
  flat varying float kind;
  uniform sampler2D relief;
  uniform float assembly;
  uniform mat3 normalMatrix;
  #ifdef PASSAGE
    varying vec4 corridor;
    uniform vec3 view;
  #else
    uniform vec4 torch;
    uniform vec4 worker;
    uniform vec4 bounds;
    uniform sampler2D deck;
    varying float cutHeight;
  #endif
  float spot(vec2 d) { return exp(-dot(d,d)); }
  float stripe(float s, float width, float aa) {
    return 1. - smoothstep(width - aa, width + aa, abs(s));
  }
  void main(){
    float buildGlow = 0.;
    #ifdef PASSAGE
      if (assembly < .58) {
        // Plausible slowed umbilical build: keel/deck extends first,
        // lower hull rises next, upper bulkheads rise with the room frame,
        // and the roof seals last with a subtle warm construction edge.
        float spanY = corridor.z + .60;
        float front = (smoothstep(.015,.185,assembly) - .5) * spanY - .06;
        float t = clamp((corridor.y + spanY*.5 + .06)/spanY,0.,1.);
        float deckY = -.80 + .96 * smoothstep(.015,.16,assembly - .07*t);
        float wallY = .16 + 1.18 * smoothstep(.11,.31,assembly - .08*t);
        float upperY = 1.34 + 1.24 * smoothstep(.27,.49,assembly - .07*t);
        float ceiling = min(upperY, max(deckY, wallY));
        if (corridor.y > front || P.y > ceiling) discard;
        float edgeDist = min(front - corridor.y, ceiling - P.y);
        buildGlow = exp(-34. * max(0., edgeDist)) * (1. - smoothstep(.48, .58, assembly));
      }
      if (corridor.w < 0.) {
        if (abs(corridor.x) < .84 * view.z) discard;
      } else if (kind != 4. && P.y > corridor.w) discard;
      if (kind == 4. && P.y < -10.) discard;
    #else
      if (P.y > cutHeight) discard;
    #endif
    if (kind == 5. || kind == 12.) {
      gl_FragColor = vec4(paint,1.);
    } else {
      vec3 n = normalize(N);
      vec3 e = normalize(eye);
      vec3 ln = normalize(vLocalN);
      vec3 a = abs(ln);
      // Continuous 3D box-edge distance eliminates bevel UV/fwidth smearing on RoundedBoxGeometry.
      vec3 q = max(vEdge - abs(vPoint), vec3(0.));
      float d = max(min(q.x, q.y), min(max(q.x, q.y), q.z));
      vec2 local, margin, dist2;
      if (a.y >= max(a.x, a.z)) { local = vPoint.xz; margin = vEdge.xz; dist2 = q.xz; }
      else if (a.z >= a.x) { local = vPoint.xy; margin = vEdge.xy; dist2 = q.xy; }
      else { local = vPoint.zy; margin = vEdge.zy; dist2 = q.zy; }

      // True triplanar sampling of brushed steel eliminates mip seams across rounded chamfers.
      vec3 a2 = a * a;
      vec3 a4 = a2 * a2;
      vec3 tw = a4 * a4;
      tw /= max(.0001, tw.x + tw.y + tw.z);
      vec2 off = vec2(P.x + P.z, P.y) * .011;
      #ifdef PASSAGE
        vec2 topUv = vPoint.zx + off;
      #else
        vec2 topUv = vPoint.xz + off;
      #endif
      vec4 mill = texture2D(relief, topUv) * tw.y
                + texture2D(relief, vPoint.xy + off) * tw.z
                + texture2D(relief, vPoint.zy + off) * tw.x;

      float grain = mill.x - .5;
      float rolled = mill.y - .5;
      float aa = clamp(.62 * length(fwidth(vPoint)), .0005, .042);
      float bevel = stripe(d, .0055, aa);
      float edgeAO = 1. - .26 * exp(-48. * d);
      float depth = edgeAO;
      float bump = grain * .055;

      // Differentiate material response from albedo (rubber vs steel vs copper/brass).
      float lum = dot(paint, vec3(.299, .587, .114));
      float warmth = clamp((paint.r - paint.b) * 2.2, 0., 1.);
      float isRubber = 1. - smoothstep(.16, .28, lum);
      float isMetal = smoothstep(.18, .36, lum) * (1. - .35 * step(7.5, kind) * step(kind, 8.5));
      float shininess = mix(14., mix(34., 46., warmth), isMetal);

      vec3 tint = paint * mix(vec3(.88, .82, .74), vec3(.93, .85, .72), warmth);
      if (kind == 1. || kind == 2. || kind == 8.) {
        // Recessed double-bevel perimeter channels and physically scaled countersunk bolts.
        float rimLine = stripe(d - .022, .0045, aa);
        float innerLip = stripe(d - .030, .0022, aa);
        float seat = length(dist2 - vec2(.052, .044));
        // Repeating mid-span fasteners along edges longer than 0.6 m.
        if (margin.x > .32) {
          float spanX = max(.01, margin.x - .052);
          float countX = max(1., floor(spanX / .28));
          float rx = abs(mod(abs(local.x) + spanX / (2. * countX), spanX / countX) - spanX / (2. * countX));
          float midX = length(vec2(rx, dist2.y - .044));
          if (abs(local.x) < margin.x - .11) seat = min(seat, midX);
        }
        if (margin.y > .32) {
          float spanY = max(.01, margin.y - .044);
          float countY = max(1., floor(spanY / .28));
          float ry = abs(mod(abs(local.y) + spanY / (2. * countY), spanY / countY) - spanY / (2. * countY));
          float midY = length(vec2(dist2.x - .052, ry));
          if (abs(local.y) < margin.y - .11) seat = min(seat, midY);
        }
        float groove = stripe(seat - .013, .0045, aa);
        float head = stripe(seat, .0085, aa);
        depth *= 1. - .70 * rimLine - .76 * groove;
        tint += vec3(.095, .078, .064) * (innerLip * .48 + head * .95);
        bump += (innerLip - rimLine) * .18;

        // Subtle recessed stiffening frame on broad service/hull panels.
        if ((kind == 2. || kind == 8.) && min(margin.x, margin.y) > .24) {
          float subD = min(dist2.x - .11, dist2.y - .11);
          float subGroove = stripe(subD, .0045, aa) * step(0., subD + .02);
          float subLip = stripe(subD - .008, .0022, aa) * step(0., subD + .02);
          depth *= 1. - .42 * subGroove;
          tint += vec3(.055, .048, .042) * subLip;
          bump += (subLip - subGroove) * .12;
        }
        if (kind == 1.) {
          float tread = smoothstep(.046, .078, d);
          float slope = mill.w - .5;
          depth *= mix(1., .46 + mill.z * .80, tread);
          tint += vec3(.084, .066, .052) * tread * slope;
          bump += tread * slope * .55;
        }
      }
      if (kind == 4. && a.y > .5) {
        // Machined laminated cutaway bulkhead cross-section: outer steel skins + insulated core.
        float core = 1. - smoothstep(.022, .036, abs(local.y));
        float skinLine = stripe(abs(local.y) - .042, .004, aa);
        depth *= mix(1., .44, core) * (1. - .55 * skinLine);
        tint += vec3(.08, .07, .06) * stripe(abs(local.y) - .052, .003, aa);
      }
      if (kind == 6.) {
        // Crisp anti-aliased industrial 45-degree hazard chevrons with subtle edge wear.
        float phase = (local.x - .72 * local.y) * 9.5;
        float band = abs(fract(phase) - .5);
        float chevron = smoothstep(.24 - aa * 4.5, .24 + aa * 4.5, band);
        tint *= mix(.085, .88, chevron);
        tint += vec3(.06, .05, .04) * bevel * (1. - chevron);
      }

      // Micro-normal perturbation for crisp stamped tread and seam catchlights.
      vec3 tAxis = normalize(cross(abs(n.y) < .95 ? vec3(0., 1., 0.) : vec3(1., 0., 0.), n));
      vec3 sn = normalize(n + tAxis * bump);
      vec3 vn = normalize(normalMatrix * sn);
      float rim = 1. - max(0., dot(vn, e));

      // Orbital key sun, cool steel fill, and grounded hemisphere bounce.
      float key = max(0., dot(sn, normalize(vec3(-.54, .82, .38))));
      float fill = max(0., dot(sn, normalize(vec3(.64, .34, -.68))));
      float hemi = sn.y * .5 + .5;
      vec3 c = max(tint, vec3(.001)) * depth * (.56 + .44 * rolled + .28 * grain);
      vec3 ambientLight = mix(vec3(.23, .19, .17), vec3(.34, .33, .36), hemi);
      c *= ambientLight + vec3(.78, .77, .82) * key + vec3(.14, .18, .25) * fill;

      vec3 refl = reflect(-e, vn);
      float gloss = pow(max(.0001, dot(refl, normalize(vec3(.39, .61, .73)))), shininess);
      float rimGloss = pow(max(.0001, dot(refl, normalize(vec3(-.58, .44, -.68)))), shininess * .5);
      vec3 specTint = mix(vec3(.095, .088, .082), tint * .22 + vec3(.06, .05, .035), warmth * isMetal);
      float specGain = mix(.32, 1.0, 1. - isRubber);
      c += specTint * specGain * (gloss * .68 + rimGloss * .18 + rim * rim * .135 + bevel * (.22 + .12 * hemi)) * (.86 + .40 * grain);

      float bounce = 0.;
      #ifdef PASSAGE
        float u = abs(corridor.x), z = corridor.y;
        float gap = corridor.z;
        float len = max(.24, gap - .162);
        float count = max(1., floor(len / 1.339) + 1.);
        float pitch = min(1.339, len / count);
        float bayPhase = clamp(floor(z / pitch + (count - 1.) * .5 + .5), 0., count - 1.);
        float longitudinal = z - bayPhase * pitch + (count - 1.) * .5 * pitch;
        float ribDist = abs(abs(longitudinal) - pitch * .5);
        float within = 1. - smoothstep(.668, .796, u);
        float nearLamp = spot(vec2(longitudinal * 4.5, (P.y - 1.718) * 3.0)) * within;
        float end = abs(abs(z) - gap * .5);
        float inWall = 1. - smoothstep(.697, .784, u);
        float ambient = .44 + .56 * smoothstep(.03, .48, end);
        float floorShade = 1. - .78 * pow(clamp(u / .686, 0., 1.), 2.8);
        float inside = step(-.01, P.y);
        float reflected = spot(vec2((u - .485) * 3.2, longitudinal * 3.55));
        float sill = spot(vec2(end * 4.2, (u - .29) * 3.1));
        float floorBand = 1. - smoothstep(.08, .25, P.y);
        // Floor-wall corner shadow, collar threshold depth, and structural rib contact lines.
        c *= mix(vec3(1.), floorShade * ambient * vec3(.84, .69, .56), floorBand * within * inside);
        c *= 1. - .46 * inWall * exp(-13. * max(0., P.y - .06)) * smoothstep(.04, .11, P.y);
        c *= 1. - .58 * spot(vec2((u - .665) * 6., longitudinal * 6.)) * floorBand;
        // Rib & collar vertical contact AO along interior walls and deck seams.
        float ribAO = .28 * exp(-22. * ribDist) * step(.45, gap);
        float collarAO = .32 * exp(-15. * end);
        float soffitAO = .26 * inWall * exp(-9. * abs(P.y - 2.02)) * smoothstep(1.75, 2.02, P.y);
        c *= 1. - clamp((ribAO + collarAO) * within * inside + soffitAO, 0., .52);

        bounce = .66 * nearLamp + inWall * (.068 + exp(-5. * end) * .185);
        bounce += floorBand * inside * within * (.255 * reflected + .325 * sill + .125);
        c += vec3(.052, .016, .005) * inWall * spot(vec2(max(0., abs(longitudinal) - .28) * 11., (P.y - 2.035) * 9.));
        c += vec3(.126, .036, .006) * nearLamp * nearLamp;
        // Warm indirect light across the tread, strongest in front of the work lights.
        c *= 1. + floorBand * inside * within * (.095 + .198 * reflected);
        float lampCone = spot(vec2(longitudinal * 3.8, (P.y - 1.56) * 1.48));
        c += vec3(.042, .019, .007) * lampCone * within * inWall;
        // Subtle warm assembly seam glow while corridor is being constructed.
        c += vec3(1., .52, .16) * buildGlow * .65;
      #else
        // The chamber remembers actual support, spine and footlight positions.
        // A worker also casts a broad, moving penumbra on the deck.
        float floorBand = 1. - smoothstep(.082, .34, abs(P.y));
        float walker = 0.;
        vec3 delta = torch.xyz - P;
        float projection = clamp(torch.w, 0., 1.);
        if (floorBand > .001) {
          vec3 baked = texture2D(deck, P.xz / bounds.xy + .5).rgb;
          float deployed = smoothstep(.18, .42, assembly);
          vec2 foot = (P.xz - worker.xz - vec2(.39, -.27)) / vec2(.466, .368);
          walker = worker.w * spot(foot);
          float shadow = 1. - deployed * (.72 * baked.r + .70 * baked.b);
          float room = 1. - smoothstep(.61, .79, assembly);
          shadow *= mix(.56, 1., room);
          c *= mix(vec3(1.), vec3(.845, .758, .695) * max(.165, shadow), floorBand);
          bounce += floorBand * (.022 + 1.76 * baked.g * deployed) * (1. - .60 * baked.r) * (.76 + .56 * mill.w);
          if (kind == 1.) {
            c *= mix(.85, 1.14, mill.z) * (.72 + .28 * max(.2, shadow));
            c += vec3(.038, .024, .010) * max(0., mill.w - .46) * (.14 + 2.35 * baked.g);
            c *= 1. - .44 * exp(-44. * d);
          }
          bounce += floorBand * .63 * projection * spot(delta.xz * .87);
          c += floorBand * .011 * vec3(1., .38, .07) * baked.g * mill.z;
        }
        float height = clamp(P.y * .43, 0., 1.);
        float ao = .64 + .36 * height;
        c *= mix(ao, 1., floorBand);
        // Subtle floor-wall contact shadow on rising hull panels and interior wall trim.
        if (kind == 8. || kind == 11.) {
          c *= 1. - .34 * exp(-10. * max(0., P.y - .24));
        }
        if (kind == 8.) bounce += .54 * spot(vec2((P.y - 1.92) * 3.5, local.x * 1.85));
        float dist = dot(delta, delta);
        float facing = max(0., dot(n, normalize(delta + vec3(.0001))));
        float arc = projection / (1. + dist * 2.76);
        vec3 incident = vec3(.313, .424, .577) * (.34 + .66 * facing);
        vec3 molten = vec3(.591, .185, .038) * (.25 + .75 * facing);
        c += arc * (incident * (.12 + 2.26 * tint) + molten * (.46 + tint));
        c *= 1. - .51 * walker;
        bounce *= 1. - .77 * walker;
      #endif
      c += vec3(1., .415, .106) * bounce * (.026 + tint * .79);
      if (kind == 7.) c *= 1. - .67 * exp(-34. * dist2.x);
      gl_FragColor = vec4(max(c, vec3(.001)), 1.);
    }
    #include <colorspace_fragment>
  }
`;

// Finish codes in the GPU instance stream: 0 steel, 1 ribbed tread,
// 2 service plate, 4 moving cut edge, 5 lamp, 6 hazard marking,
// 7 gallery leaf, 8 hull panel, 11 hull trim (cutaway),
// 12 hull lamp (cutaway).
let atlas: T.DataTexture | undefined;
let users = 0;

export function foundry(passage = false) {
  const relief = (atlas ??= milledSteel());
  users++;
  const shadows = passage ? undefined : deckLight();
  const view = new T.Vector3(-32, 58, 0);
  const torch = new T.Vector4(0, 0, 0, 0);
  const bounds = new T.Vector4(1, 1, 0, 0);
  const worker = new T.Vector4(0, 0, 0, 0);
  const assembly = { value: 1 };
  const uniforms = {
    assembly,
    deck: { value: shadows?.map },
    worker: { value: worker },
    relief: { value: relief },
    view: { value: view },
    torch: { value: torch },
    bounds: { value: bounds },
  };
  return {
    view,
    relief,
    torch,
    bounds,
    assembly,
    worker,
    shadows,
    metal(vertexColors = false) {
      return new T.ShaderMaterial({
        vertexColors,
        defines: passage ? { PASSAGE: 1 } : {},
        uniforms,
        vertexShader: vertex,
        fragmentShader: fragment,
        userData: { workshop: true, passage },
        toneMapped: false,
      });
    },
    dispose() {
      shadows?.map.dispose();
      if (--users === 0) {
        relief.dispose();
        atlas = undefined;
      }
    },
  };
}
export type Foundry = ReturnType<typeof foundry>;
