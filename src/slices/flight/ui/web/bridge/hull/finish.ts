// The second UV set is authored per pressure plate in Blender. Its integer
// part selects a coating, its fractional part selects a relief island. The
// lighting UVs, dynamic room IDs and furniture reservations stay independent.
export const finishVertex = `
  #ifndef USE_UV1
    attribute vec2 uv1;
  #endif
  varying vec2 form;
  varying vec3 toObserver;
  flat varying float coat;
  flat varying vec2 orientation;
`;

export const finishFragment = `
  uniform sampler2D plates;
  uniform sampler2D skyMetal;
  uniform mat3 skyBasis;
  varying vec2 form;
  varying vec3 toObserver;
  flat varying float coat;
  flat varying vec2 orientation;

  vec3 plating(vec3 light, vec3 N, vec3 grain, float tooling, float rough, float resolution) {
    // Decode a tangent basis from the actual plate, including sloped armour.
    // A cut or rotation never moves the fasteners relative to the sheet.
    vec3 px=dFdx(p),py=dFdy(p);
    vec2 a=dFdx(form), b=dFdy(form);
    vec3 H=vec3(0.);
    float ao=1., mill=.615;
    // Broad fairings and the observation deck span several ordinary
    // sheets. Lay strip stock in metres instead of stretching one bolt
    // pattern across ten metres of roof. Keep explicit gradients at seams.
    float area=abs(a.x*b.y-a.y*b.x);
    bool broad=area>0.&&length(cross(px,py))>area*19.;
    if(broad&&abs(N.y)>.7){
      vec2 units=p.xz/vec2(3.62,.935);
      vec2 scaleUV=vec2(2030.,494.)/2048.;
      vec2 uv=vec2(9.,1033.)/2048.+fract(units)*scaleUV;
      vec4 detail=textureGrad(plates,uv,px.xz/vec2(3.62,.935)*scaleUV,py.xz/vec2(3.62,.935)*scaleUV);
      H.xz=detail.rg*2.-1.;
      ao=detail.b;
      mill=detail.a;
    }else if(form.y>.001&&!broad){
      vec4 relief=texture2D(plates,form);
      float signUV=sign(a.x*b.y-b.x*a.y);
      vec3 u=px*b.y-py*a.y, v=py*a.x-px*b.x;
      vec2 slopes=relief.rg*2.-1.;
      H=signUV*(slopes.x*u*inversesqrt(max(1e-18,dot(u,u)))+
                slopes.y*v*inversesqrt(max(1e-18,dot(v,v))));
      ao=relief.b;
      mill=relief.a;
    }else{
      // Cylinders and unplated corners use only the rolled finish within
      // the unbroken centre of the maintenance cover.
      vec2 st=abs(N.y)>.68?p.xz:abs(N.x)>.68?p.zy:p.xy;
      vec2 uv=vec2(.218,.231)+.057*sin(st*9.+st.yx*.34);
      vec4 steel=texture2D(plates,uv);
      mill=mix(mill,steel.a,.66);
      ao=.61+.39*steel.b;
    }

    float scale=1.-smoothstep(.012,.044,resolution);
    float enamel=1.-step(.5,abs(coat-3.));
    float copper=1.-step(.5,abs(coat-4.));
    float insulator=1.-step(.5,abs(coat-6.));
    float glass=step(6.5,coat);
    float worn=(1.-smoothstep(.29,.505,mill))*smoothstep(.025,.27,length(H)+abs(tooling))*(1.-glass-insulator);
    float metal=1.-.86*enamel-insulator-.94*glass;
    float gouge=clamp(1.9*tooling+.8*(.59-rough),-.3,.24)*scale;
    float micro=mix(.46,.29,copper)+.32*insulator-.31*glass+.052*enamel;
    micro=clamp(micro+(mill-.615)*.62+(rough-.58)*.85,.21,.87);
    vec3 n=normalize(N+1.24*H+grain*scale*(1.51-.91*glass));
    vec3 view=normalize(toObserver);
    mat2 spin=mat2(orientation.x,-orientation.y,orientation.y,orientation.x);
    n.xz=spin*n.xz;
    N.xz=spin*N.xz;
    view.xz=spin*view.xz;
    float angle=clamp(abs(dot(view,n)),0.,1.);
    float fr=pow(1.-angle,4.);

    vec3 iron=vec3(.104,.114,.126);
    vec3 base=coat<1.5?iron:coat<2.5?vec3(.053,.061,.076):
      coat<3.5?light:coat<4.5?vec3(.31,.126,.044):
      coat<5.5?vec3(.031,.035,.044):coat<6.5?vec3(.011,.013,.016):vec3(.018,.042,.071);
    // Retain low-frequency baked colour and contact shadows. On the
    // exposed planes add reflected starlight, leaving gaskets matte.
    float luma=dot(light,vec3(.24,.67,.09));
    float bounce=clamp(.08+3.0*sqrt(max(0.,luma)),.12,1.29);
    vec3 c=mix(light,base*bounce,.245-.12*enamel);
    c=mix(c,iron*1.31,.53*worn);
    vec3 sun=normalize(vec3(.275,.587,-.762));
    vec3 warm=normalize(vec3(-.834,.228,.455));
    float relief=dot(n-N,sun)*1.26+dot(n-N,warm)*.55;
    c*=clamp(.94+relief+gouge,.24,1.63);
    vec3 r=reflect(-view,n);
    vec3 s=skyBasis*r;
    vec2 uv=vec2(.567+atan(s.x,s.z)*.159154943,.5+asin(clamp(s.y,-1.,1.))*.318309886);
    vec3 nebula=textureLod(skyMetal,uv,5.65*micro).rgb;
    float cavity=smoothstep(.003,.077,luma);
    float gloss=clamp(1.-micro,.09,.89);
    float power=14.+gloss*gloss*166.;
    vec3 key=vec3(.49,.71,1.)*pow(max(0.,dot(r,sun)),power);
    vec3 rim=vec3(.90,.51,.24)*pow(max(0.,dot(r,warm)),power*.63);
    vec3 bounceLight=vec3(.41,.256,.157)*pow(max(0.,dot(r,normalize(vec3(.642,-.179,.722)))),power*.52);
    float falloff=.15+.85*cavity;
    float shine=(.11+.75*metal+glass-.093*insulator)*falloff;
    c*=mix(vec3(.58,.64,.72),vec3(1.0,.974,.95),smoothstep(-.64,.94,dot(n,sun)));
    c+=shine*(key+rim+bounceLight)*(.19+gloss*.79)*mix(vec3(1.),vec3(.86,.49,.23),copper);
    c+=nebula*shine*(.61+.76*fr);
    c+=worn*vec3(.148,.136,.116)*(1.+fr)*falloff;
    c+=vec3(.079,.12,.19)*fr*(.21+.79*metal)*falloff;
    return max(vec3(.0015),c*ao*ao);
  }
`;
