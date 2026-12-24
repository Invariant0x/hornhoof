import * as T from "three";
import { FullScreenQuad } from "three/addons/postprocessing/Pass.js";

// One pass for the whole lens. Small highlights may bloom, the text and
// grain always come from the original, unblurred image at level zero.
const fragmentShader = `
  varying vec2 texel;
  uniform sampler2D frame;
  void main(){
    vec3 base = textureLod(frame, texel, 0.).rgb;
    vec3 detail = textureLod(frame, texel, 1.1).rgb;
    vec3 near = textureLod(frame, texel, 2.8).rgb;
    vec3 far = textureLod(frame, texel, 4.5).rgb;
    vec3 high = clamp(.125 * (base - detail), -.12*base,.12*base);
    vec3 halo = max(near-.26,0.)*.183 + max(far-.144,0.)*.221;
    gl_FragColor=vec4(base + high + halo, 1.);
    #include <tonemapping_fragment>
    #include <colorspace_fragment>
  }`;

function makeTarget(samples) {
  return new T.WebGLRenderTarget(1, 1, {
    type:T.HalfFloatType, samples, generateMipmaps:true,
    minFilter:T.LinearMipmapLinearFilter,
  });
}

function lens(renderer, scene, camera) {
  const output = new FullScreenQuad(new T.ShaderMaterial({
    depthTest: false, depthWrite: false, uniforms:{frame:{value:null}},
    vertexShader: 'varying vec2 texel; void main(){texel=uv;gl_Position=vec4(position.xy,0.,1.);}',
    fragmentShader,
  }));
  const motion=makeTarget(0);
  const still=makeTarget(Math.min(2,renderer.capabilities.maxSamples));

  function resize(w,h){
    still.setSize(w,h);
    const ratio=Math.min(1,Math.sqrt(1.85e6/(w*h)));
    motion.setSize(Math.round(w*ratio),Math.round(h*ratio));
    renderer.initRenderTarget(motion);
    renderer.initRenderTarget(still);
  }
  function render(active) {
    const target=active?motion:still;
    renderer.setRenderTarget(target);
    renderer.render(scene,camera);
    renderer.setRenderTarget(null);
    output.material.uniforms.frame.value=target.texture;
    output.render(renderer);
  }
  return {resize,render};
}

export function paint(renderer, scene, camera, prepare) {
  const optics=renderer.extensions.has('EXT_color_buffer_float')?lens(renderer,scene,camera):null;
  let pending=0;
  let settle=0;

  function draw(moving){
    pending=0;
    if(document.hidden||renderer.domElement.hidden)return;
    prepare();
    if(optics) optics.render(moving);
    else renderer.render(scene,camera);
  }
  // Coalesce high frequency trackpad and pointer events. Draw exactly once
  // at inspection resolution when movement stops. No loop while parked.
  function settleCamera(){
    clearTimeout(settle);
    cancelAnimationFrame(pending);
    pending=requestAnimationFrame(()=>draw(false));
  }
  function move(){
    if(!pending)pending=requestAnimationFrame(()=>draw(true));
    clearTimeout(settle);
    settle=setTimeout(settleCamera,130);
  }
  function resize(){
    const density=Math.max(devicePixelRatio,1.4);
    const cap=innerWidth<720 ? 2.6e6 : 5.25e6;
    const ratio=Math.min(density,2.5,Math.sqrt(cap/(innerWidth*innerHeight)));
    renderer.setSize(innerWidth,innerHeight,false);
    renderer.setPixelRatio(ratio);
    optics?.resize(renderer.domElement.width,renderer.domElement.height);
  }
  document.addEventListener('visibilitychange',settleCamera);
  return {move,resize,settleCamera};
}
