#version 300 es
precision highp float; in vec2 v_uv; out vec4 outc;
uniform vec2 u_size,u_point; uniform vec3 u_light; uniform float u_press,u_sheen; uniform float u_matte,u_dark,u_time,u_k,u_dens,u_wedge,u_shape,u_art,u_layers,u_level;
uniform vec4 u_box[4]; uniform vec4 u_prop[4]; uniform vec3 u_film[4],u_body[4],u_deep[4];
uniform mat2 u_inv; uniform vec2 u_mid,u_cen,u_dn; uniform vec3 u_depth; uniform vec2 u_ribs; uniform float u_live,u_board; uniform vec3 u_metal; uniform float u_see,u_lift,u_shade,u_px,u_strata,u_fade; uniform vec3 u_set[3]; uniform vec4 u_lay[10]; uniform sampler2D u_tex; uniform vec4 u_texbox;
float box(vec2 p,vec2 b,float r){r=min(r,min(b.x,b.y));vec2 q=abs(p)-b+r;return min(max(q.x,q.y),0.)+length(max(q,0.))-r;}
float smin(float a,float b,float k){float h=max(k-abs(a-b),0.)/max(k,.001);return min(a,b)-h*h*k*.25;}
// The cartridge outline, in units of 1/96 of its half width. Both shoulders fall at the light's 10 degrees, and a narrower foot goes in the slot.
// g insets it, so whatever sits inside keeps the same outline with nested corners.
const float FALL=.1763;
float body(vec2 c,float g,float r){r=max(r-g,3.);float i=g+r,x=96.-i,k=56.-.0875*i,t=-62.+i*1.0154+(x-56.)*FALL;vec2 v[6];v[0]=vec2(-x,t);v[1]=vec2(-k,-62.+i);v[2]=vec2(k,-62.+i);v[3]=vec2(x,t);v[4]=vec2(x,42.-i);v[5]=vec2(-x,42.-i);
  float d=dot(c-v[0],c-v[0]),q=1.;for(int a=0,b=5;a<6;b=a,a++){vec2 e=v[b]-v[a],w=c-v[a],h=w-e*clamp(dot(w,e)/dot(e,e),0.,1.);d=min(d,dot(h,h));bvec3 u=bvec3(c.y>=v[a].y,c.y<v[b].y,e.x*w.y>e.y*w.x);if(all(u)||all(not(u)))q=-q;}return q*sqrt(d)-r;}
float slab(vec2 c,float s,float g,float r){c/=s;return s*smin(body(c,g,r/s),box(c-vec2(0.,40.),vec2(72.-g,22.-g),4.),3.);}
float window(vec2 c,float s){return box(c-vec2(0.,-16.*s),vec2(58.5,39.)*s,4.*s);}
// Height measured along the ridges: level at the foot, falling with the shoulders at the top.
float level(vec2 q){return q.y-max(abs(q.x)-56.,0.)*FALL*clamp((42.-q.y)/104.,0.,1.);}
const float RT=-53.,RP=15.;
float seg(vec2 p,vec2 a,vec2 b){vec2 e=b-a,w=p-a;return length(w-e*clamp(dot(w,e)/dot(e,e),0.,1.));}
// Six traces a side, one from a contact to each ridge. They nest, so none cross.
float traces(vec2 q){vec2 p=vec2(abs(q.x),q.y);float d=99.;if(p.x<34.||p.x>73.)return d;for(int i=0;i<6;i++){float n=float(i),a=38.25+4.5*n,y=34.+1.25*n,x=62.+1.2*n,l=RT+RP*(n+.5),e=l+13.*FALL*(42.-l)/104.;
  d=min(d,min(min(seg(p,vec2(a,50.),vec2(a,y+1.4)),seg(p,vec2(a,y+1.4),vec2(a+1.4,y))),min(seg(p,vec2(a+1.4,y),vec2(max(x-1.4,a+1.5),y)),min(seg(p,vec2(x-1.4,y),vec2(x,y-1.4)),min(seg(p,vec2(x,y-1.4),vec2(x,e)),seg(p,vec2(x,e),vec2(71.,e)))))));}return d;}
float lobe(int i,vec2 p){vec4 b=u_box[i];vec4 q=u_prop[i];if(b.z<.5)return 999.;vec2 c=p-b.xy;
  float d=box(c,b.zw,q.x);
  if(u_shape>.5&&i==0){float s=b.z/96.;d=u_shape>2.5?window(c,s):u_shape>1.5?slab(c,s,5.,q.x):slab(c,s,0.,q.x);}
  return d;}
float field(vec2 p){float d=999.;for(int i=0;i<4;i++)d=smin(d,lobe(i,p),u_k);return d;}
float g_soft=1.;
float cured(int i,vec2 p){float lean=(p.y-u_box[i].y)*.176;if(u_prop[i].w>0.)return 1.-smoothstep(-g_soft,g_soft,p.x-u_prop[i].w+lean);
  float f=u_prop[i].z;if(f<=0.)return 0.;float w=u_box[i].z+u_box[i].w*.176+2.;return 1.-smoothstep(-g_soft,g_soft,p.x-u_box[i].x-mix(-w,w,f)+lean);}
void mixw(vec2 p,out vec3 film,out vec3 body,out vec3 deep,out float wet,out vec4 near,out float front){
  film=body=deep=vec3(0.);wet=front=0.;float s=0.;near=u_box[0];float best=1e5;
  for(int i=0;i<4;i++){if(u_box[i].z<.5)continue;float d=lobe(i,p);float w=exp(-max(d+3.,0.)/(1.2*g_soft));float q=cured(i,p);s+=w;
    film+=mix(u_film[i],u_set[0],q)*w;body+=mix(u_body[i],u_set[1],q)*w;deep+=mix(u_deep[i],u_set[2],q)*w;wet+=u_prop[i].y*(1.-q)*w;front+=4.*q*(1.-q)*w;if(d<best){best=d;near=u_box[i];}}
  s=max(s,1e-6);film/=s;body/=s;deep/=s;wet/=s;front/=s;}
// A moulded radius on the cartridge grows with it. Everything else keeps the 2.6px jacket.
float bevel(float wet){return u_shape>.5&&u_shape<1.5?clamp(2.5*u_box[0].z/96.,2.,6.5):2.6;}
float height(vec2 p,float bv){float in_=max(0.,-field(p));float x=in_/bv;float e=exp(-2.*x);return bv*(1.-e)/(1.+e);}
vec3 pig(vec3 f,vec3 b,vec3 d,float t){return t<1.?mix(f,b,smoothstep(0.,1.,t)):mix(b,d,smoothstep(1.,2.,t));}
vec3 split(float x,float w){vec3 q=(vec3(x)+vec3(1.15,0.,-1.15))/w;return exp(-q*q);}
vec3 stripe(float x,float w){vec3 q=abs(vec3(x)+vec3(1.3,0.,-1.3));return 1.-smoothstep(w-1.1,w+1.1,q);}
// Clear cut glass: flat facets, one tilted reflection, and light that only breaks into colour at the edges.
vec3 glass(vec2 p,float d,vec4 near,float grain){
  vec2 e=vec2(1.,0.);vec2 g=normalize(vec2(field(p+e.xy)-field(p-e.xy),field(p+e.yx)-field(p-e.yx))+1e-5);
  float x=-d,F=min(6.,min(near.z,near.w)*.3),y=dot(g,u_dn);vec2 q=p-near.xy;float v=q.y/near.w;
  vec3 face=mix(mix(vec3(.87,.895,.93),vec3(.965,.975,.99),smoothstep(-1.,1.,v)),mix(vec3(.017,.020,.026),vec3(.046,.052,.064),smoothstep(-1.,1.,v)),u_dark);
  float facet=1.-smoothstep(F-.6,F+.6,x);
  vec3 up=mix(vec3(1.),vec3(.40,.44,.50),u_dark),side=mix(vec3(.60,.645,.71),vec3(.080,.090,.110),u_dark),low=mix(vec3(.42,.47,.55),vec3(.135,.152,.182),u_dark);
  vec3 cut=mix(mix(side,up,smoothstep(.05,-.85,y)),low,smoothstep(.15,.95,y));cut*=mix(1.06,.94,smoothstep(0.,F,x));
  float shift=(u_light.x-.5)*u_light.z*near.z*.9+u_sheen*near.z;float sx=q.x+q.y*.176-near.z*.30-shift;
  vec3 band=stripe(sx,near.w*.30)*.75+stripe(sx-near.w*.52,near.w*.055);
  float live=1.-u_matte;vec3 c=face+band*mix(.035,.050,u_dark)*live;c-=(band-band.gbr)*mix(.22,.0,u_dark)*live;c+=(band-band.gbr)*mix(0.,.022,u_dark)*live;
  c=mix(c,cut,facet*mix(1.,.35,u_matte));
  vec3 rim=split(x-F,1.15);float turn=.35+.65*abs(y);c=mix(c,c*(1.-rim.bgr*.34*turn),(1.-u_dark)*live);c+=rim*u_dark*.15*turn*live;
  c+=split(x-1.6,.8)*mix(.10,.34,u_dark)*smoothstep(.1,-.7,y)*live;
  c=mix(c,mix(vec3(.30,.345,.42),vec3(.30,.33,.385),u_dark),(1.-smoothstep(.2,1.3,x))*mix(.70,.80,u_dark));
  // frosted: the same slab, gone milky
  vec3 milk=mix(vec3(.70,.725,.76),vec3(.105,.115,.132),u_dark);c=mix(c,milk*(1.+(grain-.5)*.22),u_matte*.72);
  if(u_prop[0].y<.5&&u_box[1].z>.5){float t=exp(-max(0.,lobe(0,p))/mix(9.,7.,u_dark));c=mix(c,mix(u_set[1],u_set[0],.35),t*.62*live);}
  return c;}
float hash(vec2 p){return fract(sin(dot(p,vec2(12.9898,78.233)))*43758.5453);}
vec3 enc(vec3 c){c=clamp(c,0.,1.);return mix(12.92*c,1.055*pow(c,vec3(1./2.4))-.055,step(.0031308,c));}
void main(){
  vec2 uv=v_uv;vec2 sp=vec2(uv.x,1.-uv.y)*u_size;vec2 p=u_inv*(sp-u_mid)+u_cen;float d=field(p);vec3 F,B,D;float wet;vec4 near;float front;g_soft=d>0.?9.:1.;mixw(p,F,B,D,wet,near,front);float bv=bevel(wet);
  // Stone below: a tight contact shadow, then the casting's own colour where light came through it.
  float ex=clamp(min(near.z,near.w)*.15,2.5,10.)*(1.-.6*u_press);vec2 em=min(sp,u_size-sp);float fade=smoothstep(0.,12.,min(em.x,em.y));
  vec2 ps=p-u_depth.xy*u_depth.z;float lower=field(ps-vec2(ex*.15,ex*.75));float spread=exp(-max(0.,lower)/(ex*.95));float contact=exp(-max(0.,field(ps-vec2(0.,1.2)))/1.5);
  float sa=mix(.30,.10,u_dark)*spread*mix(.45,1.,smoothstep(near.y-near.w,near.y+near.w,p.y))*(1.-.6*u_matte);vec3 sc=mix(mix(B,F,.30),mix(B,F,.15),u_dark);
  sa*=1.-.35*wet;sc=mix(sc,mix(vec3(.30,.36,.46),vec3(.22,.25,.30),u_dark)+(split(lower-ex*.55,ex*.30)-split(lower-ex*.55,ex*.30).gbr)*.30,wet);float ca=mix(.26,.55,u_dark)*contact;if(u_shape>.5&&u_shape<1.5){sa*=mix(.80,.45,u_dark);sc=mix(sc,vec3(.035,.045,.075),mix(.45,.2,u_dark));ca*=1.25;}vec3 halo=mix(sc,D*.25,ca/(ca+sa+1e-4));float ha=(1.-(1.-sa)*(1.-ca))*fade*(1.-u_lift);float see=1.;
  float a=1.-smoothstep(-.6*u_px,.6*u_px,d);vec3 col=halo;
  if(a>0.){
    float e=.75;float hL=height(p-vec2(e,0.),bv),hR=height(p+vec2(e,0.),bv),hU=height(p-vec2(0.,e),bv),hD=height(p+vec2(0.,e),bv),h=height(p,bv);
    vec2 gr=vec2(hR-hL,hD-hU)/(2.*e);vec2 rel=(p-near.xy)/near.zw;
    vec2 crown=rel*.035;float rip=0.;
    vec3 n=normalize(vec3(-gr*1.35+crown+rip,1.));float slope=1.-n.z;
    float plateau=h/bv;vec2 refr=-n.xy*(bv*1.1+1.5);
    float t=mix(.12,1.,smoothstep(.35,1.,plateau))*u_dens*mix(1.,.86,wet);bool shell=u_shape>.5&&u_shape<1.5;float bare=1.;if(shell)t=mix(.72,1.,plateau)*u_dens;if(u_wedge>.5)t=plateau*mix(.04,2.,clamp((p.x+refr.x-near.x+near.z)/(2.*near.z),0.,1.));
    vec3 f=F,b=B,dp=D;float line=0.,under_=0.;vec3 seam=vec3(0.);
    if(u_layers>.5){float y=near.y+near.w-(p.y+refr.y)+sin((p.x+refr.x)*.019+2.)*1.1;float top=0.;
      for(int i=0;i<10;i++){if(float(i)>=u_layers)break;vec4 L=u_lay[i];float hgt=abs(L.a);float w=smoothstep(top-.6,top+.6,y);
        f=mix(f,L.rgb,w);b=mix(b,L.rgb*mix(L.rgb,vec3(1.),.10)*.62,w);dp=mix(dp,L.rgb*L.rgb*L.rgb*.40,w);
        if(i>0){float g=y-top;line=max(line,exp(-pow((g-.7)/.6,2.)));under_=max(under_,exp(-pow((g+1.4)/1.3,2.)));if(L.a<0.)seam=max(seam,split(g-1.8,1.0));}top+=hgt;}
      t=plateau*mix(1.45,.62,clamp(y/max(top,1.),0.,1.));}
    vec3 c=pig(f,b,dp,t);c*=1.-.22*under_;
    // light enters at the top and collects low inside the body
    float pool=smoothstep(.05,1.15,rel.y-rel.x*.17)*plateau;c=mix(c,pig(f,b,dp,t*.35),pool*mix(.26,.62,wet)*(1.-step(.5,u_wedge)));c*=mix(.93,1.04,smoothstep(-1.,1.,rel.y));
    c+=f*line*.16;c=mix(c,vec3(1.),seam*.92);
    if(u_shape>.5&&u_shape<1.5){float s=near.z/96.;vec2 qr=p-near.xy,q=qr/s;float px=u_px/s,ax=abs(q.x),fine=smoothstep(.55,1.05,s),sharp=1.-u_matte;
      #define FILL(D) (1.-smoothstep(-.6*px,.6*px,D))
      #define LINE(D,W) (1.-smoothstep(W*.5-.5*px,W*.5+.5*px,abs(D)))
      vec3 gold=u_metal;float wd=window(qr,s)/s,lv=level(q);
      // a parting line just inside the edge, and a faintly darker face within it
      float sd=d/s+3.2;c=mix(c,pig(f,b,dp,t*1.12),FILL(sd)*.55);c*=1.-.30*LINE(sd,.55)*fine;c+=f*.20*LINE(sd+.75,.5)*fine*smoothstep(.2,-.6,q.y/62.);
      // the board, seen through the clear shell
      if(fine>0.&&wd>0.){float td=traces(q);float lit=smoothstep(-3.,3.,q.y-mix(64.,-64.,u_live));vec3 tc=mix(b*1.5,f*.95,lit);float seen=fine*(1.-u_see);
        c*=1.-.26*(1.-smoothstep(.2,1.5,traces(q-vec2(0.,.7))))*seen;c=mix(c,tc,(1.-smoothstep(.16-.5*px,.40+.5*px,td))*seen*mix(.34,.56,lit));c+=f*.035*exp(-td*td/1.6)*lit*seen;}
      if(u_board>.5){float chip=box(q-vec2(0.,-14.),vec2(30.,17.),2.);float leg=abs(fract(q.y/4.+.5)-.5)*4.;float legs=FILL(max(leg-.9,max(abs(ax-32.5)-3.2,abs(q.y+14.)-15.)));
        c=mix(c,gold*.62,legs);for(int i=0;i<5;i++){float y=-26.+6.*float(i);float w=min(seg(vec2(ax,q.y),vec2(36.,y),vec2(44.+2.*float(i),y)),seg(vec2(ax,q.y),vec2(44.+2.*float(i),y),vec2(44.+2.*float(i),24.+2.*float(i))));c=mix(c,gold*.36,(1.-smoothstep(.3-.5*px,.3+.5*px,w))*.8);}
        c*=1.-.45*exp(-max(chip,0.)/2.5);c=mix(c,mix(vec3(.020,.024,.034),vec3(.045,.052,.070),smoothstep(0.,-32.,q.y)),FILL(chip));c+=vec3(.20,.23,.30)*LINE(chip+.8,.5)*smoothstep(0.,-1.,(q.y+14.)/17.);c+=f*.05*FILL(box(q-vec2(0.,-14.),vec2(22.,10.),1.));}
      // window frame: a step down, dark above and lit below
      if(u_board<.5){float fd=wd-3.;float turn=clamp((q.y+16.)/36.,-1.,1.);c=mix(c,mix(dp*.75,b*.95,smoothstep(-.9,1.,turn)),FILL(fd)*.92);c+=f*.26*LINE(fd-.15,.7)*smoothstep(.1,1.,turn)*sharp;c*=1.-.30*LINE(fd-.2,.8)*smoothstep(.1,-1.,turn);c+=f*.10*LINE(wd-.5,.5)*sharp;
      float room=FILL(wd);see=mix(1.,mix(1.,.10,room),u_see);c=mix(c,dp*.6,room*.5);}
      // ridges: six cut bars a side, set in a channel. Each one is a revision, newest at the top.
      if(u_ribs.x>=0.&&ax>66.){float cd=box(vec2(ax-81.,lv-(RT+RP*3.)),vec2(11.6,RP*3.+1.2),4.);float ch=FILL(cd);c=mix(c,dp*.62,ch*.92);c+=f*.20*LINE(cd-.3,.6)*smoothstep(0.,40.,lv+8.)*sharp;c*=1.-.25*LINE(cd-.4,.9)*smoothstep(0.,-40.,lv+8.);
        float l=(lv-RT)/RP+u_ribs.y,k=floor(l),v=(fract(l)-.5)*2.;float bd=box(vec2(ax-81.,v*RP*.5),vec2(10.6,RP*.5-.5),1.2);float on=k<u_ribs.x&&k>=0.?1.:0.;
        vec4 Y=u_lay[int(clamp(k,0.,7.))];vec3 rf=Y.rgb*.86,rb=Y.rgb*mix(Y.rgb,vec3(1.),.06)*.44;
        vec3 rc=mix(rb,rf,.30*smoothstep(.5,-1.,v));rc*=mix(1.,.80,smoothstep(-.2,1.,v))*mix(1.,.86,smoothstep(6.,11.,ax-81.));
        rc*=mix(1.22,.70,smoothstep(-1.,1.,v));float bar=smoothstep(0.,1.6,-bd);rc*=mix(.62,1.,bar);float roll=exp(-pow((v+.70-.05*sin(k*2.1))/.13,2.));rc+=mix(rf,vec3(1.),.45)*roll*bar*sharp*mix(.16,.34,smoothstep(10.,-9.,(ax-81.)*sign(q.x)))*fine;rc+=rf*.16*exp(-pow((v-.82)/.12,2.))*bar*sharp;bare=mix(bare,.8,FILL(bd));
        // two fine cuts for grip
        float cut=min(abs(v*RP*.5-1.6),abs(v*RP*.5+1.6));float gx=1.-smoothstep(7.1,7.5,abs(ax-81.));float ag=Y.a<0.?1.:0.;
        rc*=1.-.34*(1.-smoothstep(.22,.22+px,cut))*gx*fine*(1.-ag);rc+=rf*.22*(1.-smoothstep(.2,.2+px,abs(cut-.55)))*gx*fine*(1.-ag);
        // the agent's: one line of split light instead
        float ay=v*RP*.5;vec3 sp2=exp(-pow((vec3(ay)+vec3(.40,0.,-.40)*fine)/max(.50,px*.8),vec3(2.)));rc*=1.-.30*exp(-pow(ay/1.5,2.))*gx*ag*fine;rc=mix(rc,vec3(.93,.95,1.),sp2*gx*ag*mix(.95,.82,fine));
        c=mix(c,rc,FILL(bd)*on*FILL(cd+1.));}
      // contacts: gold fingers on the dark foot, with a gap in the middle that keys it
      float foot=FILL(box(q-vec2(0.,52.),vec2(67.,6.6),2.));c=mix(c,dp*.55,foot*.85);c+=f*.15*LINE(box(q-vec2(0.,52.),vec2(67.,6.6),2.)-.3,.5)*smoothstep(46.,58.,q.y)*sharp;
      float cell=(fract(ax/4.5)-.5)*4.5;float pin=FILL(box(vec2(cell,q.y-52.2),vec2(1.35,4.9),.9))*step(4.5,ax)*step(ax,63.);float gy=(q.y-47.)/10.;
      vec3 g3=gold*mix(1.25,.62,gy);g3+=mix(gold,vec3(1.),.35)*.72*exp(-pow((gy-.22)/.07,2.))*sharp;float sweep=q.x/64.;g3*=.72+.50*exp(-pow((sweep+.38)/.34,2.))+.22*exp(-pow((sweep-.55)/.22,2.));g3*=1.-.45*smoothstep(.55,1.35,abs(cell+.15))*fine;g3+=gold*.5*exp(-pow((gy-.80)/.06,2.))*fine;c=mix(c,mix(g3,g3*f*1.5,.07),pin*.95);}
    if(u_art>0.){float s=near.z/96.;vec2 par=(u_point-.5)*vec2(-9.,-7.)*s;vec2 q=(p+refr*.5+par-u_texbox.xy)/u_texbox.zw;
      float m=u_shape>1.5?d+1.6:window(p-near.xy,s);if(m<1.){vec3 art=texture(u_tex,clamp(q,0.,1.)).rgb;art=art*art;art=art*mix(vec3(1.),f*1.2,.12)+b*.02;float thr=u_shape>1.5?m:window(p-near.xy-vec2(.6,3.4)*s,s);art*=1.-.62*smoothstep(-2.6*s,1.2*s,thr);art*=1.-.22*exp(min(m,0.)/(2.2*s));if(shell)bare*=smoothstep(-.5,.5,m);
        c=mix(c,art*mix(.16,1.,u_art),(1.-smoothstep(-.7*u_px,.7*u_px,m))*(1.-u_see));
      // one pane of glass over the picture
      vec2 g=(p-near.xy)/s;float sx=g.x+g.y*FALL+18.;c+=vec3(.75,.85,1.)*(stripe(sx*s,15.*s).g*.028+stripe((sx-24.)*s,2.6*s).g*.022)*(1.-smoothstep(-1.,0.,m))*(1.-u_see)*(1.-u_matte);}}
    float g1=hash(floor((p-near.xy)*2.+.5)),g2=hash(floor((p-near.xy)+7.5)),live=(1.-u_matte);vec3 white=vec3(1.,.992,.98);
    if(shell){float y=dot(n.xy,u_dn),side=dot(n.xy,vec2(u_dn.y,-u_dn.x)),curve=smoothstep(.015,.16,slope),glint=.5+.5*smoothstep(.9,-.7,rel.x);live*=mix(1.,.86,u_dark);
      c*=mix(1.,clamp(1.-.62*y,.45,1.6),curve);
      // light that crossed the shell leaves through its lower edge
      c=mix(c,f*.80,smoothstep(.20,.80,y)*curve*.34*(1.-u_matte*.6));c+=f*.10*smoothstep(.35,.8,abs(side))*curve*live;
      // a softbox mirrored in the polished radius: a hard-edged band, brightest to the left
      float strip=smoothstep(-.20,-.30,y)*smoothstep(-.72,-.56,y);c+=f*.14*smoothstep(-.1,-.6,y)*curve*live;c+=mix(f,white,.72)*strip*curve*glint*.70*live;
      c+=mix(f,white,.4)*pow(1.-n.z,3.)*.16*live;
      // satin face: a broad sheen broken up by moulding grain
      float sheen=exp(-pow((rel.y+.86-rel.x*.15)/.62,2.))*.75+exp(-pow((rel.y-.30+rel.x*.5)/.5,2.))*.18;float gr_=((g1-.5)*.65+(g2-.5)*.35)*plateau*bare;
      c+=mix(f,white,.30)*sheen*plateau*bare*.060*live;c*=1.+gr_*mix(.13,.17,u_dark);c+=mix(f,white,.5)*step(.975,g1)*sheen*plateau*bare*.05*live;
      c*=mix(1.06,.86,smoothstep(-1.,1.,rel.y));c=mix(c,b*.30,smoothstep(-1.1,-.05,d)*.55);}
    else{
    float y=dot(n.xy,u_dn);float soft=smoothstep(-.05,-.50,y)*(1.-.35*smoothstep(-.72,-.98,y));float rib=exp(-pow((y+.40)*5.4,2.));float bounce=smoothstep(.14,.72,y);
    float face=smoothstep(.02,.22,slope);
    // set: a 2px clear jacket and one crisp shoulder line. wet: a broad soft reflection.
    live*=mix(1.,mix(.52,.9,wet),u_dark);c=mix(c,mix(f,white,.22),soft*face*mix(.30,.50,wet)*live);c+=white*rib*face*mix(.07,.30,wet)*live;c=mix(c,f,bounce*face*mix(.30,.55,wet)*live);
    float shoulder=exp(-pow((d+1.7)/.62,2.))*smoothstep(.1,.75,-y);c=mix(c,mix(f,white,.6),shoulder*mix(.55,.15,wet)*live);
    float lip=exp(-pow((d+2.1)/.8,2.))*smoothstep(.1,.8,y);c=mix(c,f,lip*.42*(1.-wet)*live);
    // the softbox, at 10 degrees, faint on the polished top face
    float sx=rel.x*near.z,sy=rel.y*near.w;float win=smoothstep(-9.,9.,-(sy-sx*.176+near.w*.25))*plateau;c+=mix(b,white,.35)*win*.030*(1.-.4*wet)*live;
    float edge=smoothstep(-1.15,-.1,d);c=mix(c,b*.62,edge*.55);}
    vec2 lp=p-u_light.xy*u_size;c+=mix(f,white,.35)*u_light.z*.05*exp(-dot(lp,lp)/(near.w*near.w*1.1));c*=1.-.07*u_press;
    if(wet>.001)c=mix(c,glass(p,d,near,hash(floor(p*2.))),wet);c+=mix(f,white,.7)*front*.55;c*=1.-.22*u_matte;c*=1.-u_shade;if(u_shape<.5||u_shape>1.5)see=mix(1.,mix(.92,.46,plateau),u_see);col=c;}
  // Highlights roll off instead of clipping, so a bright pigment keeps its hue.
  col=mix(col,vec3(1.)-exp(-(col-.75)*4.)*.25,step(.75,col));
  // The side of the slab, seen when it is tipped back. Walk down the edge to the first point inside the shape.
  float wa=0.;vec3 wc=vec3(0.);
  if(u_depth.z>.01&&d>-1.5&&d<length(u_depth.xy)*u_depth.z+1.5){float L=max(length(u_depth.xy),.001),t=max(d,0.)/L,m=d;
    for(int i=0;i<8;i++){if(t>u_depth.z)break;float q=field(p-u_depth.xy*t);m=min(m,q);if(q<.06)break;t+=max(q,.12)/L;}
    t=min(t,u_depth.z);m=min(m,field(p-u_depth.xy*t));float fe=field(p-u_depth.xy*u_depth.z);float hi=u_depth.z;bool hit=m<=.06;if(fe>=0.){float lo=t;for(int i=0;i<9;i++){float x1=mix(lo,hi,.382),x2=mix(lo,hi,.618);if(field(p-u_depth.xy*x1)<field(p-u_depth.xy*x2))hi=x2;else lo=x1;}hi=.5*(lo+hi);fe=field(p-u_depth.xy*hi);}
    if(fe<0.&&!hit){for(int i=0;i<9;i++){float h=.5*(t+hi);if(field(p-u_depth.xy*h)<0.)hi=h;else t=h;}t=hi;m=fe;}m=min(m,fe);vec2 hp=p-u_depth.xy*t;vec2 e=vec2(1.,0.);
    vec2 g=normalize(vec2(field(hp+e.xy)-field(hp-e.xy),field(hp+e.yx)-field(hp-e.yx))+1e-5);float side=.5+.5*dot(g,vec2(u_dn.y,-u_dn.x));float q=t/u_depth.z;
    wa=1.-smoothstep(-.6*u_px,.6*u_px,m);vec3 f=F,b=B,dp=D;float seam=0.,cut=0.;
    if(u_strata>.5){float l=(1.-q)*u_strata;int k=int(clamp(floor(l),0.,u_strata-1.));vec4 Y=u_lay[k];f=Y.rgb*.72;b=Y.rgb*mix(Y.rgb,vec3(1.),.10)*.72;dp=b*.7;cut=1.-smoothstep(.06,.22,abs(fract(l+.5)-.5));seam=Y.a<0.?1.-smoothstep(.08,.30,abs(fract(l)-.5)):0.;q=.25;}
    wc=mix(mix(b,dp,smoothstep(0.,.55,q)),mix(b,f,.45),smoothstep(.55,1.,q)*.8)*mix(.72,1.18,side);wc+=f*.35*exp(-pow((t-.9)/.8,2.));wc*=1.-.5*cut;wc=mix(wc,vec3(.92,.96,1.),seam*.8);wc*=1.-.25*u_matte;
    if(wet>.001){vec3 gw=mix(mix(vec3(.50,.55,.63),vec3(.82,.86,.92),side),mix(vec3(.10,.115,.14),vec3(.30,.33,.39),side),u_dark);vec3 sp3=split(q*u_depth.z-u_depth.z*.6,1.3);gw+=(sp3-sp3.gbr)*.30;wc=mix(wc,gw,wet);}
    wa*=mix(1.,.80,wet*u_see);}
  vec3 H=enc(halo),T=enc(col),W=enc(wc);float at=a*see;vec3 U=W*wa+H*ha*(1.-wa);float ua=wa+ha*(1.-wa);
  float al=at+ua*(1.-at);vec3 o=T*at+U*(1.-at)+(hash(sp)-.5)/255.*al;outc=vec4(clamp(o,0.,al),al)*u_fade;}
