import { jetLength } from "./hull/profile";
import * as T from "three";
import panoramaUrl from "../assets/models/deepspace.jpg";
import type { Thruster } from "./hull/profile";
import { type Tools } from "./parts";

export const ISO = { angle: -0.55, tilt: 0.471 };
export const REAR = { angle: -Math.PI / 2, tilt: 0.236 };
export function bearing(angle: number, tilt: number) {
  return new T.Vector3(Math.sin(angle) * Math.cos(tilt), Math.sin(tilt), Math.cos(angle) * Math.cos(tilt));
}

export function makeSpace(loader: T.TextureLoader, tools: Tools) {
  const scene = new T.Scene();
  const camera = new T.PerspectiveCamera(50, 1, 0.1, 450);
  // The metal sees a filtered copy of this same sky. Keep the full-size
  // equirectangular backdrop out of the reflection mip chain.
  const image = document.createElement("canvas");
  image.width = 1024;
  image.height = 512;
  const probe = new T.CanvasTexture(image);
  probe.wrapS = T.RepeatWrapping;
  probe.colorSpace = T.SRGBColorSpace;
  const sky = loader.load(panoramaUrl, (source) => {
    const c = image.getContext("2d");
    if (!c) return;
    c.imageSmoothingEnabled = true;
    c.imageSmoothingQuality = "high";
    c.drawImage(source.image as CanvasImageSource, 0, 0, image.width, image.height);
    probe.needsUpdate = true;
  });

  sky.colorSpace = T.SRGBColorSpace;
  sky.generateMipmaps = false;
  sky.minFilter = T.LinearFilter;
  sky.wrapS = T.RepeatWrapping;
  const front = bearing(ISO.angle, ISO.tilt).negate();
  const right = new T.Vector3().crossVectors(front, new T.Vector3(0, 1, 0)).normalize();
  const up = new T.Vector3().crossVectors(right, front);
  // Deep sky is fixed on the celestial sphere. Only the cloud of ice near the ship moves.
  const material = new T.ShaderMaterial({
    side: T.BackSide,
    depthWrite: false,
    depthTest: false,
    uniforms: {
      sky: { value: sky },

      front: { value: front },
      right: { value: right },
      up: { value: up },
    },
    vertexShader: `
      varying vec3 dir;
      void main(){dir=position;gl_Position=projectionMatrix*viewMatrix*vec4(position,1.0);}
    `,
    fragmentShader: `
      varying vec3 dir;
      uniform sampler2D sky;
      uniform vec3 front,up,right;
      void main(){
        vec3 r=normalize(dir);
        vec2 uv=vec2(.567+atan(dot(r,right),dot(r,front))*.159154943,.5+asin(clamp(dot(r,up),-1.,1.))*.318309886);
        vec3 light=textureLod(sky,uv,0.).rgb;
        gl_FragColor=vec4(mix(light,light.bgr,.06)*vec3(.74,.91,1.09),1.);
        #include <colorspace_fragment>
      }
    `,
  });
  const dome = new T.Mesh(new T.SphereGeometry(300, 64, 32), material);
  dome.renderOrder = -2;
  scene.add(dome);
  const sun = tools.glow(scene, 0x98daff, [179, -6, 0], 77, 0.8);
  tools.glow(scene, 0xf1faff, [178, -5.96, 0], 18, 1);
  const light = new T.Mesh(new T.SphereGeometry(1.1, 18, 12), new T.MeshBasicMaterial({ color: 0xe6fbff }));
  light.position.set(177, -5.93, 0);
  scene.add(light);

  const createStars = (count: number, near: boolean) => {
    const cloud = new T.BufferGeometry();
    const xyz = new Float32Array(count * 3),
      seeds = new Float32Array(count);
    for (let i = 0; i < count; i++) {
      const d = tools.rand() * 2 * Math.PI,
        r = near ? 3.8 + tools.rand() * 35 : 200;
      const x = tools.rand() * 2 - 1;
      const f = near ? r : r * Math.sqrt(1 - x * x);
      xyz.set([x * (near ? 54 : r), Math.sin(d) * f, Math.cos(d) * f], i * 3);
      seeds[i] = tools.rand();
    }
    cloud.setAttribute("position", new T.BufferAttribute(xyz, 3));
    cloud.setAttribute("seed", new T.BufferAttribute(seeds, 1));
    const m = new T.ShaderMaterial({
      uniforms: { time: { value: 0 }, density: { value: 1 }, travel: { value: near ? 1 : 0 } },
      transparent: true,
      depthWrite: false,
      blending: T.AdditiveBlending,
      vertexShader: `
        attribute float seed;
        varying float lum;
        uniform float time,density,travel;
        void main(){
          vec3 p=position;
          float k=1.;
          float w=seed*seed*seed;
          if (travel>.5){
            p.x=mod(p.x+54.-time*(4.55+seed*3.18),108.)-54.;
            k=(1.-smoothstep(36.,54.,abs(p.x)))*(.28+13./max(7.,length(p)));
          }
          gl_Position=projectionMatrix*modelViewMatrix*vec4(p,1.);
          gl_PointSize=clamp(density*(1.15+2.6*w)*k,.65,6.);
          lum=(.19+.6*w)*(.91+.09*sin(seed*196.+time*(.7+seed)))*k;
        }
      `,
      fragmentShader: `
        varying float lum;
        void main(){
          float v=length(gl_PointCoord-.5);
          float a=lum*(1.-smoothstep(.0,.5,v));
          gl_FragColor=vec4(.70,.85,1.,a);
        }
      `,
    });
    const obj = new T.Points(cloud, m);
    obj.frustumCulled = false;
    scene.add(obj);
    return m;
  };
  // Floating ice glints use actual 3-D velocities. Only the nearby particles
  // elongate and traverse the field quickly; nebulae stay at infinity.
  const count = 542;
  const trailGeo = new T.BufferGeometry();
  const streaks = new Float32Array(count * 6),
    ages = new Float32Array(count * 2),
    edge = new Float32Array(count * 2);
  for (let i = 0; i < count; i++) {
    const a = tools.rand() * 2 * Math.PI,
      r = 3.5 + tools.rand() * 17;
    const v = [tools.rand() * 66 - 33, r * Math.sin(a), r * Math.cos(a)];
    streaks.set(v, i * 6);
    streaks.set(v, i * 6 + 3);
    ages[i * 2] = ages[i * 2 + 1] = tools.rand();
    edge[i * 2 + 1] = 1;
  }
  trailGeo.setAttribute("position", new T.BufferAttribute(streaks, 3));
  trailGeo.setAttribute("age", new T.BufferAttribute(ages, 1));
  trailGeo.setAttribute("edge", new T.BufferAttribute(edge, 1));
  const motion = new T.ShaderMaterial({
    uniforms: { time: { value: 0 } },
    blending: T.AdditiveBlending,
    transparent: true,
    depthWrite: false,
    vertexShader: `
      uniform float time;attribute float age,edge;varying float opacity;
      void main(){
        vec3 head=position;
        head.x=mod(head.x+33.-time*(7.28+age*5.27),66.)-33.;
        float nearWeight=1.-smoothstep(4.,28.,length(head));
        opacity=(1.-edge)*(.31+.57*age)*nearWeight;
        head.x+=edge*(.076+.169*age)*nearWeight;
        gl_Position=projectionMatrix*viewMatrix*vec4(head,1.);
      }
    `,
    fragmentShader: `varying float opacity;void main(){ gl_FragColor=vec4(.68,.86,1.,opacity);}`,
  });
  const stream = new T.LineSegments(trailGeo, motion);
  stream.frustumCulled = false;
  scene.add(stream);
  const deep = createStars(3700, false);
  const dust = createStars(2450, true);
  return {
    scene,
    camera,
    reflection: {
      texture: probe,
      basis: new T.Matrix3().set(right.x, right.y, right.z, up.x, up.y, up.z, front.x, front.y, front.z),
    },
    draw(orientation: T.Quaternion, aspect: number, time: number, density: number, zoom: number) {
      camera.aspect = aspect;
      camera.fov = (2 * Math.atan(Math.min(0.465, 0.822 / aspect) / Math.pow(zoom, 0.22)) * 180) / Math.PI;
      camera.quaternion.copy(orientation);
      camera.updateProjectionMatrix();
      for (const m of [deep, dust]) {
        m.uniforms.time!.value = time;
        m.uniforms.density!.value = density;
      }
      motion.uniforms.time!.value = time;
      sun.material.opacity = 0.76 + Math.sin(time * 0.38) * 0.07;
    },
  };
}

// A round jet aligned with each engine. The shader integrates light through
// the exhaust volume along the viewing ray, including from directly astern.
export function plasma(parent: T.Group, tools: Tools) {
  const jets: Array<{ material: T.ShaderMaterial; jet: T.Mesh; halo: T.Sprite }> = [];
  const geo = new T.BoxGeometry(1, 1, 1);
  for (let i = 0; i < 6; i++) {
    const material = new T.ShaderMaterial({
      uniforms: { time: { value: 0 }, phase: { value: i * 2.3 } },
      side: T.FrontSide,
      transparent: true,
      depthWrite: false,
      blending: T.AdditiveBlending,
      vertexShader: `
        varying vec3 eye,surface;
        void main() {
          eye=(inverse(modelMatrix)*vec4(cameraPosition,1.)).xyz;
          surface=position;
          gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);
        }
      `,
      fragmentShader: `
        varying vec3 eye,surface;
        uniform float time,phase;
        void main(){
          vec3 ray=normalize(surface-eye);
          vec3 end=(sign(ray)*.5-surface)/(ray+vec3(1e-7));
          float dist=min(1.73,min(end.x,min(end.y,end.z)));
          float inner=0.,outer=0.;
          for(int j=0;j<12;j++) {
            vec3 p=surface+dist*ray*((float(j)+.5)/12.);
            float h=.5-p.x;
            float pulse=.86+.08*sin(phase+time*5.-h*12.)+.06*sin(phase-time*3.2+h*23.);
            float w=(.1+.07*h)*pulse;
            float d=dot(p.yz,p.yz)/(w*w);
            float e=max(0.,1.-h);
            inner+=exp(-1.9*d)*e*e*sqrt(e);
            outer+=exp(-.37*d)*e*e;
          }
          vec3 c=vec3(.46,.74,.91)*inner+vec3(.164,.35,.48)*outer*.51;
          gl_FragColor=vec4(c*dist*.229,1.);
        }
      `,
    });
    const jet = new T.Mesh(geo, material);
    const halo = tools.glow(parent, 0x73d9ff, [0, 0, 0], 1, 0.62);
    parent.add(jet);
    jets.push({ jet, material, halo });
  }
  return (time: number, ports: readonly Thruster[]) => {
    for (const [i, { material, jet, halo }] of jets.entries()) {
      const port = ports[i];
      jet.visible = halo.visible = Boolean(port);
      if (!port) continue;
      const { x, y, z, radius: r } = port;
      const len = jetLength(r);
      jet.scale.set(len, 2.86 * r, 2.86 * r);
      jet.position.set(x - len * 0.5, z, -y);
      halo.position.set(x - 0.058 * r, z, -y);
      halo.scale.setScalar(r * 4.04);
      material.uniforms.time!.value = time;
      halo.material.opacity = 0.61 + Math.sin(time * 3 + i) * 0.047;
    }
  };
}
