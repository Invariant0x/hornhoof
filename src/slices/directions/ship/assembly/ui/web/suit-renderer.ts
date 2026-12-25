import * as T from "three";
import { body, jetAngle, jetLength, jetPivot, jointCount, rig } from "./pose";
import { suitGeometry } from "./suit";
import type { Foundry } from "./foundry";

const vertexShader = /* glsl */ `
  attribute vec3 dye;
  attribute vec2 part;
  uniform mat4 joints[${jointCount}];
  varying vec3 P, N, eye, base, local;
  varying float finish, occlusion;
  void main() {
    mat4 joint = joints[int(part.x)];
    vec3 point = (joint * vec4(position, 1.)).xyz;
    P = (instanceMatrix * vec4(point, 1.)).xyz;
    // Analytic normal of the moulded lens. Avoid a star-shaped reflection
    // where the radial rings of the faceplate converge at the centre.
    vec3 face = part.y == 3.
      ? vec3(230. * position.x / (.196 * 196.), 118. * (position.y + .009) / (.132 * 132.), 1.)
      : normal;
    N = mat3(instanceMatrix) * mat3(joint) * face;
    local = position;
    base = dye;
    finish = part.y;
    // Soft occlusion below the helmet and between the pack and upper limbs.
    vec3 chest = point * mat3(joints[0]);
    float nearHead = 1. - smoothstep(.21,.39,length(point - joints[1][3].xyz));
    float nearTorso = 1. - smoothstep(.22,.37,length(chest * vec3(1.,.44,1.)));
    occlusion = part.x == 1. ? 1. : 1. - .48 * nearHead;
    if (part.x > 2.5) occlusion *= 1. - .48 * nearTorso;
    vec4 mv = modelViewMatrix * vec4(P, 1.);
    eye = -mv.xyz * normalMatrix;
    gl_Position = projectionMatrix * mv;
  }
`;

const fragmentShader = /* glsl */ `
  uniform vec4 torch;
  uniform vec3 thrust;
  uniform sampler2D relief;
  varying vec3 P, N, eye, base, local;
  varying float finish, occlusion;

  // The ship's horned H, printed on both upper sleeves without a decal map.
  float segment(vec2 p, vec2 a, vec2 b) {
    vec2 d = b - a;
    return length(p - a - d * clamp(dot(p - a,d) / dot(d,d),0.,1.));
  }
  float insignia() {
    vec2 p = vec2(abs(local.z), -local.y - .008) * 610. + vec2(0.,20.);
    float d = min(segment(p,vec2(0.,5.),vec2(11.,12.)),segment(p,vec2(11.,12.),vec2(16.,11.)));
    d = min(d,segment(p,vec2(16.,11.),vec2(21.,5.)));
    d = min(d,segment(p,vec2(13.,12.),vec2(13.,26.)));
    d = min(d,segment(p,vec2(13.,26.),vec2(0.,35.)));
    d = min(d,segment(p,vec2(6.,14.),vec2(6.,25.)));
    d = min(d,segment(p,vec2(0.,19.),vec2(6.,19.)));
    float aa = clamp(.5 * length(fwidth(p)),.3,2.);
    return 1. - smoothstep(1.2-aa,1.2+aa,d);
  }

  // Analytic reflection of orbital light and the warm deck below. Directions
  // live in deck coordinates so the glints travel as the camera or head turns.
  vec3 visor(vec3 r, float rim) {
    float horizon = r.y + .12 * r.x;
    vec3 color = mix(vec3(.002,.007,.017), vec3(.025,.098,.19), smoothstep(-.1,.8,horizon));
    color += vec3(.32,.45,.59) * pow(clamp(horizon,0.,1.), 6.);
    color += vec3(.34,.14,.035) * exp(-9. * abs(horizon + .56));
    float edge = exp(-66. * abs(horizon + .22));
    float windows = smoothstep(.03,.16,abs(sin(r.x * 14. + r.z * 9.)));
    color += vec3(.97,.63,.31) * edge * (.17 + .51 * windows);
    float strip = dot(r, normalize(vec3(-.58,.47,.65)));
    float arch = exp(-70. * abs(strip - .34)) + .32 * exp(-64. * abs(strip - .26));
    color += vec3(.78,.91,1.) * arch * smoothstep(.16,.66,r.y);
    color += vec3(1.,.88,.63) * pow(max(0.,dot(r,normalize(vec3(.64,.71,-.28)))), 78.);
    return color + vec3(.19,.36,.53) * rim * rim * rim;
  }

  void main() {
    vec3 n = normalize(N), e = normalize(eye);
    vec3 r = reflect(-e, n);
    float rim = 1. - clamp(dot(e,n), 0., 1.);
    vec3 delta = torch.xyz - P;
    vec3 light = normalize(delta + vec3(.00001));
    float flare = torch.w / (1. + 2.8 * dot(delta,delta));
    vec3 color;
    if (finish > 4.5) {
      color = base + vec3(.25,.72,.95) * thrust.x;
    } else if (finish > 3.5) {
      color = base;
    } else if (finish > 2.5) {
      color = visor(r, rim);
      float flash = max(0., dot(r, light));
      color += vec3(.79,1.04,1.2) * torch.w * (pow(flash,78.) * 2.4 + .28 * pow(flash,9.));
    } else {
      vec3 key = normalize(vec3(-.56,.8,.38));
      vec3 sky = normalize(vec3(.66,.36,-.66));
      vec2 uv = vec2(local.x + .6 * local.z, local.y + .3 * local.z);
      vec2 grain = texture2D(relief, uv * 1.14).xy - .5;
      float fabric = 1. - step(.5,finish);
      float metal = step(1.5,finish);
      float weave = (grain.x * .48 + grain.y * .24) * fabric;
      if (finish < -.5 && finish > -1.5) {
        // A welt with parallel running stitches, filtered at orbital distance.
        float aa = fwidth(local.x) + .0001;
        float x = abs(local.x);
        float channel = 1. - smoothstep(.002 - aa,.002 + aa,x);
        float thread = 1. - smoothstep(.001 - aa,.001 + aa,abs(x-.005));
        float stitch = .5 + .5 * sin(local.y * 540.);
        weave += (.23 * thread * stitch - .49 * channel) * (1. - smoothstep(.003,.012,aa));
      }
      float lightSide = max(0.,dot(key,n));
      float coldSide = max(0.,dot(sky,n));
      vec3 ambient = mix(vec3(.164,.113,.091),vec3(.286,.311,.369),n.y*.5+.5);
      vec3 diffuse = ambient + vec3(.79,.69,.59) * lightSide + vec3(.17,.27,.39) * coldSide;
      vec3 cloth = base;
      if (finish < -1.5) cloth = mix(base,vec3(1.,.63,.22),insignia());
      color = cloth * (1. + weave + grain.x * .062) * diffuse * (1. - .17 * metal);
      float exponent = mix(38.,96.,metal) * (1. - .74 * fabric);
      float gloss = pow(max(0.,dot(r,key)),exponent);
      float fill = pow(max(0.,dot(r,sky)),exponent * .6);
      vec3 coat = mix(vec3(.27),base + vec3(.26),metal) * (1. - .91 * fabric);
      color += coat * (vec3(1.,.87,.7) * gloss + vec3(.58,.72,.96) * fill);
      color += vec3(.083,.14,.21) * rim * rim * (.5 + .63 * coldSide + metal);
      float bounce = flare * (.09 + .91 * max(0.,dot(n,light)));
      color += bounce * (base * vec3(1.35,1.43,1.56) + vec3(.18,.16,.12));
      color += vec3(.8,.9,1.) * flare * pow(max(0.,dot(r,light)),exponent) * (1. - .86 * fabric);
    }
    gl_FragColor = vec4(color * occlusion,1.);
    #include <colorspace_fragment>
  }
`;

// A depth-tested strip through each nozzle axis faces the eye. Its transparent
// edge falls to zero before the quad ends, including in a view up the jet.
function exhaust(pose: ReturnType<typeof rig>) {
  const positions: number[] = [], uvs: number[] = [];
  const axis = new T.Vector3(0, -Math.cos(jetAngle), -Math.sin(jetAngle));
  for (const side of [-1, 1]) {
    const point = jetPivot(side).addScaledVector(axis, jetLength + 0.008);
    for (const [x, y] of [[-1, 0], [1, 0], [-1, 1], [1, 1]] as const) {
      positions.push(point.x, point.y, point.z);
      uvs.push(x, y);
    }
  }
  const geometry = new T.BufferGeometry();
  geometry.setAttribute("position", new T.Float32BufferAttribute(positions, 3));
  geometry.setAttribute("uv", new T.Float32BufferAttribute(uvs, 2));
  geometry.setIndex([0, 1, 2, 2, 1, 3, 4, 5, 6, 6, 5, 7]);
  const material = new T.ShaderMaterial({
    transparent: true,
    side: T.DoubleSide,
    forceSinglePass: true,
    depthWrite: false,
    blending: T.AdditiveBlending,
    toneMapped: false,
    uniforms: {
      axis: { value: axis },
      torso: { value: pose.joints[body] },
      thrust: { value: pose.thrust },
    },
    vertexShader: /* glsl */ `
      uniform mat4 torso;
      uniform vec3 axis, thrust;
      varying vec2 plume;
      void main() {
        mat4 mv = modelViewMatrix * torso;
        vec3 nozzle = (mv * vec4(position,1.)).xyz;
        vec3 direction = mat3(mv) * axis;
        vec3 across = normalize(cross(direction, nozzle) + vec3(.000001));
        float surge = .315 + .027 * sin(thrust.y + position.x * 5.);
        vec3 point = nozzle + direction * uv.y * surge * thrust.x;
        point += across * uv.x * (.071 + uv.y * .021);
        plume = uv;
        gl_Position = projectionMatrix * vec4(point,1.);
      }
    `,
    fragmentShader: /* glsl */ `
      varying vec2 plume;
      uniform vec3 thrust;
      void main() {
        float x = abs(plume.x), t = plume.y;
        float core = exp(-x*x * (18. + 55.*t)) * exp(-5.*t);
        float glow = exp(-5.8*x*x) * (1.-t)*(1.-t);
        float knots = .93 + .07 * sin(37.*t - thrust.y);
        vec3 jet = vec3(.32,.73,1.) * glow * knots + vec3(.79,.93,1.) * core;
        gl_FragColor = vec4(jet, thrust.x * (1. - smoothstep(.7,1.,t)));
        #include <colorspace_fragment>
      }
    `,
  });
  const jets = new T.Mesh(geometry, material);
  jets.name = "Maneuvering jets";
  jets.matrixAutoUpdate = false;
  jets.frustumCulled = false;
  return jets;
}

export function suitRenderer(root: T.Group, foundry: Foundry) {
  const pose = rig();
  const material = new T.ShaderMaterial({
    vertexShader, fragmentShader, toneMapped: false,
    uniforms: {
      joints: { value: pose.joints },
      torch: { value: foundry.torch },
      thrust: { value: pose.thrust },
      relief: { value: foundry.relief },
    },
  });
  const suit = new T.InstancedMesh(suitGeometry(), material, 1);
  suit.name = "Suit";
  suit.frustumCulled = false;
  suit.instanceMatrix.setUsage(T.DynamicDrawUsage);
  const jets = exhaust(pose);
  root.add(suit, jets);
  return {
    show(point: T.Vector3, face: T.Vector3, p: number, reduced: boolean) {
      const center = pose.pose(point, face, p, reduced);
      foundry.worker.set(center.x, center.y, center.z, 1);
      suit.visible = true;
      suit.setMatrixAt(0, pose.root);
      suit.instanceMatrix.needsUpdate = true;
      jets.visible = pose.thrust.x > 0.01;
      jets.matrix.copy(pose.root);
      jets.matrixWorldNeedsUpdate = true;
    },
    hide() {
      suit.visible = jets.visible = false;
    },
    dispose() {
      root.remove(suit, jets);
      suit.dispose();
      suit.geometry.dispose();
      material.dispose();
      jets.geometry.dispose();
      jets.material.dispose();
    },
  };
}
