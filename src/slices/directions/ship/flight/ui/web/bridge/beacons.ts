import * as T from "three";

// A single anti-aliased decal per point in deck space. The actor, its chair
// and the foreground wall can all occlude it. No per-frame mesh rebuilds.
export function beacon(parent: T.Group, selected: boolean) {
  const tone = new T.Color(0x87e6ff);
  const clock = { value: 0 },
    age = { value: -1 },
    mode = { value: 0 };
  const material = new T.ShaderMaterial({
    depthWrite: false,
    side: T.DoubleSide,
    transparent: true,
    uniforms: { tone: { value: tone }, clock, age, mode },
    defines: selected ? { CREW: 1 } : {},
    vertexShader: `
      varying vec2 p;
      void main() {
        p=uv*2.-1.;
        gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);
      }
    `,
    fragmentShader: `
      varying vec2 p;
      uniform vec3 tone;
      uniform float clock,age,mode;
      const float tau=6.283185307;
      float ring(float r,float rad,float width,float aa){
        return 1.-smoothstep(width,min(width+aa,.24),abs(r-rad));
      }
      void main(){
        float r=length(p);
        float aa=clamp(fwidth(r)*.89,.004,.102);
        float a=atan(p.y,p.x);
        float fade=1.-smoothstep(.16,.99,max(age,0.));
        vec2 q=abs(p);
        float intensity=0.;
        #ifdef CREW
          // Four porcelain-white tips, a quiet rim and one travelling glint.
          float ph=cos(a*4.);
          float cut=1.-smoothstep(.64,.83,ph);
          float peak=pow(max(0.,cos(a-clock*.89)),16.);
          float pulse=.5+.5*sin(clock*2.);
          float d=.645+(.009*pulse);
          float t=ring(r,d,.008,aa);
          intensity=t*cut*(.61+.21*pulse+.36*peak);
          intensity+=.31*ring(r,d-.065,.003,aa)*cut;
          intensity+=ring(r,d+.042,.018,aa)*smoothstep(.88,.96,ph);
          intensity+=.124*exp(-abs(r-d)*22.);
          intensity+=.054*(1.-smoothstep(.25,d,r));
          intensity+=.29*peak*exp(-abs(r-d)*14.);
        #else
          float pulse=max(0.,age);
          float rad=.415+(.025*sin(clock*3.))+.42*pulse;
          if(mode<-.5){
            intensity=ring(abs(q.x-q.y),.0,.021,aa)*(1.-smoothstep(.22,.32,r));
          } else {
            float cut=smoothstep(.21,.37,cos(a*4.));
            intensity=.84*ring(r,rad,.016,aa)*cut;
            intensity+=.13*exp(-abs(r-rad)*18.);
            intensity+=.87*(1.-smoothstep(.048,.078+aa,r));
            if(mode>.5){
              float chevron=abs(q.x+q.y-.274);
              intensity+=.82*ring(chevron,0.,.018,aa);
            }
            if(age>0.)intensity+=.65*ring(r,rad-.14,.006,aa);
          }
        #endif
        float alpha=clamp(intensity,0.,.98)*fade*(1.-smoothstep(.86,1.,r));
        if(alpha<.007)discard;
        gl_FragColor=vec4(mix(tone,vec3(1.),clamp(intensity-.89,0.,.25)),alpha);
        #include <colorspace_fragment>
      }
    `,
  });
  const plane = new T.Mesh(new T.PlaneGeometry(selected ? 1.43 : 0.96, selected ? 1.43 : 0.96), material);
  plane.rotation.x = -Math.PI / 2;
  plane.renderOrder = selected ? 5 : 6;
  plane.visible = false;
  parent.add(plane);
  return { plane, clock, age, mode, tone };
}
