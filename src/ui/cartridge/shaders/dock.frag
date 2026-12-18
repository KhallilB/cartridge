#version 300 es
precision highp float;
in vec2 v_uv;
out vec4 outc;
uniform vec2 u_size;
uniform float u_k,u_px,u_dark,u_front,u_on,u_near,u_seat,u_dip;
uniform vec3 u_film,u_body,u_metal;
float box(vec2 p,vec2 b,float r){vec2 q=abs(p)-b+r;return min(max(q.x,q.y),0.)+length(max(q,0.))-r;}
float smin(float a,float b,float k){float h=max(k-abs(a-b),0.)/k;return min(a,b)-h*h*k*.25;}
float smax(float a,float b,float k){return -smin(-a,-b,k);}
float hash(vec2 p){return fract(sin(dot(p,vec2(12.9898,78.233)))*43758.5453);}
vec3 enc(vec3 c){c=clamp(c,0.,1.);return mix(12.92*c,1.055*pow(c,vec3(1./2.4))-.055,step(.0031308,c));}
// Two posts and a rail, cast in one piece. The tops fall outwards at 10 degrees and the inside corners are filleted.
float cradle(vec2 q){float ax=abs(q.x);float post=smax(box(vec2(ax-111.,q.y+9.),vec2(12.,22.),4.),(-(q.y+27.)+(ax-99.)*.1763)*.985,7.);return smin(post,box(q-vec2(0.,6.5),vec2(123.,6.5),5.),7.);}
float base(vec2 q){float ax=abs(q.x);return max(box(q-vec2(0.,18.),vec2(113.-max(0.,q.y-8.)*.13,13.),7.),-(q.y-6.));}
float groove(float d,float w){return exp(-d*d/(w*w));}
vec2 grad(vec2 q){vec2 e=vec2(.35,0.);return normalize(vec2(cradle(q+e.xy)-cradle(q-e.xy),cradle(q+e.yx)-cradle(q-e.yx))+1e-5);}
vec3 alb;float g1,g2;
// Matte mineral: a wide soft light from above, a low bounce, and fine grain.
vec3 stone(vec3 n,float ao){float l=clamp(dot(n,normalize(vec3(-.17,-.80,.62))),0.,1.),sky=.5-.5*n.y;
  vec3 c=alb*(mix(.40,.30,u_dark)+mix(.64,.95,u_dark)*l+.14*sky)*ao;
  float sp=pow(clamp(dot(n,normalize(vec3(-.10,-.52,.85))),0.,1.),26.);c+=mix(vec3(.10),vec3(.030,.033,.040),u_dark)*sp*ao;
  return c*(1.+((g1-.5)*.6+(g2-.5)*.4)*mix(.075,.26,u_dark));}
// Brushed plating: one bright band, a dark horizon, a little floor light.
vec3 metal(vec2 n){float y=n.y;vec3 c=u_metal*(.30+.85*smoothstep(.35,-.75,y));c=mix(c,u_metal*.16,groove(y-.28,.20));c+=mix(u_metal,vec3(1.),.5)*.85*groove(y+.42,.13)+u_metal*.40*groove(y-.78,.16);return c*(1.-.35*abs(n.x))*(1.+(g1-.5)*.10);}
void main(){vec2 uv=v_uv;vec2 sp=vec2(uv.x,1.-uv.y)*u_size;vec2 q=sp/u_k-vec2(130.,40.);if(u_front>.5)q.y-=u_dip;float ax=abs(q.x),px=u_px;
  g1=hash(floor(sp*2.+.5));g2=hash(floor(sp+3.5));alb=mix(vec3(.845,.865,.90),vec3(.040,.046,.060),u_dark);float fine=smoothstep(.55,1.,u_k);
  #define FILL(D) (1.-smoothstep(-.6*px,.6*px,D))
  vec3 c=vec3(0.);float a=0.;
  if(u_front<.5){
    // the shelf, tipped towards you
    float sd=box(q-vec2(0.,-3.),vec2(101.,10.),2.);float back=exp(-max(-sd,0.)/1.1);vec3 n=normalize(vec3(0.,-.50-back*.6,.75));
    float ao=1.-.50*exp(-max(99.5-ax,0.)/5.)-.10*exp(-max(q.y+12.,0.)/3.);
    // the shell sits close above it and blocks the light
    float under=exp(-pow(max(ax-93.,0.)/5.,2.));ao*=1.-.50*u_near*under;c=stone(n,ao);c+=u_body*mix(.30,.10,u_dark)*u_near*under*(1.-.4*smoothstep(-12.,0.,q.y));a=FILL(sd);
    // the mouth: a chamfer, then a dark well
    float md=box(q-vec2(0.,-1.),vec2(76.,9.),3.);vec2 mg=normalize(vec2(box(q-vec2(.3,-1.),vec2(76.,9.),3.)-box(q-vec2(-.3,-1.),vec2(76.,9.),3.),box(q-vec2(0.,-.7),vec2(76.,9.),3.)-box(q-vec2(0.,-1.3),vec2(76.,9.),3.))+1e-5);
    vec3 ch=stone(normalize(vec3(mg*vec2(-1.,1.)*.9,.5)),.55+.35*smoothstep(0.,-1.5,md));c=mix(c,ch,FILL(md-1.5));
    vec3 well=mix(vec3(.060,.068,.085),vec3(.004,.005,.007),u_dark)*mix(.45,1.5,smoothstep(-9.,4.,q.y));c=mix(c,well,FILL(md));
    // springs: bent strips that rise out of the well
    float cell=(fract(ax/4.5)-.5)*4.5;float has=step(4.5,ax)*step(ax,63.);float tip=-6.6+.35*sin(floor(ax/4.5)*2.4);
    float shade=box(vec2(cell-.6,q.y-tip-9.),vec2(1.25,8.),1.1);c*=1.-.45*has*(1.-smoothstep(-.4,1.2,shade));
    float pd=box(vec2(cell,q.y-tip-8.),vec2(1.2,8.),1.1);float bend=(q.y-tip)/3.2;vec3 m=metal(vec2(cell/1.35,mix(-.95,.10,clamp(bend,0.,1.))));
    m*=mix(1.,.16,smoothstep(2.2,9.5,q.y-tip))*(.75+.45*exp(-pow((q.x/64.+.38)/.4,2.)));c=mix(c,m,FILL(pd)*has);
    // the key
    float kd=box(q-vec2(0.,0.),vec2(2.5,8.4),1.);float kt=smoothstep(-8.4,-6.2,q.y);c*=1.-.4*(1.-smoothstep(0.,1.4,kd))*(1.-FILL(kd));c=mix(c,stone(normalize(vec3(q.x*.22,mix(-.9,.05,kt),.7)),mix(1.,.55,smoothstep(-6.,2.,q.y))),FILL(kd));
  }else{
    float cd=cradle(q),bd=base(q);
    // ground: contact, then a wide soft shadow
    float gd=base(q-vec2(0.,2.2));float near_=exp(-max(gd,0.)/1.8),far=exp(-max(base(q-vec2(0.,5.)),0.)/6.5);float ga=(mix(.30,.60,u_dark)*near_+mix(.15,.40,u_dark)*far)*smoothstep(8.,24.,q.y);
    ga=max(ga,mix(.16,.42,u_dark)*exp(-max(cradle(q-vec2(0.,1.6)),0.)/2.2));vec2 em=min(sp,u_size-sp);ga*=smoothstep(0.,8.,min(em.x,em.y));
    vec3 gc=mix(vec3(.030,.040,.070),vec3(0.),u_dark);c=gc;a=ga;
    // the base, set back in the rail's shadow
    float ba=FILL(bd);if(ba>0.){float r=clamp(-bd/4.,0.,1.);vec3 n=normalize(vec3(q.x/130.*.3*(1.-r),(1.-r)*(1.-r)*1.1+.10,.8));float ao=mix(.24,1.,smoothstep(12.,25.,q.y));vec3 b=stone(n,ao)*.86;
      float foot=base(q)+1.1;b+=alb*.10*groove(foot,.5)*smoothstep(22.,30.,q.y);
      // a slot with one lamp behind each window
      float sl=box(q-vec2(0.,18.9),vec2(66.,2.6),1.6);b*=1.-.45*(1.-smoothstep(0.,1.4,sl))*(1.-FILL(sl));b+=alb*.30*groove(sl-.5,.45)*smoothstep(18.9,21.4,q.y);b=mix(b,mix(vec3(.10,.115,.145),vec3(.0045,.005,.007),u_dark),FILL(sl));
      float cell=(fract(ax/4.5)-.5)*4.5;float has=step(4.5,ax)*step(ax,63.);vec2 lq=vec2(cell,q.y-18.9);float ld=box(lq,vec2(1.55,1.35),.8);float lit=smoothstep(2.,-2.,ax-u_on*66.)*step(.001,u_on);
      vec3 off=mix(vec3(.27,.30,.35),vec3(.020,.023,.030),u_dark)*(1.+.5*smoothstep(.6,-1.,lq.y));vec3 core=mix(u_film,vec3(1.),.45*exp(-dot(lq,lq)/.9));vec3 on=mix(mix(u_body*1.25,core,.34),core,u_dark);
      b=mix(b,mix(off,on,lit),FILL(ld)*has);float reach=exp(-pow(max(ax-60.*u_on,0.)/9.,2.))*step(.001,u_on);float halo=exp(-pow((q.y-18.9)/4.2,2.));b=mix(b,mix(u_body,u_film,u_dark)*mix(.9,.34,u_dark),halo*reach*(1.-FILL(ld)*has)*mix(.34,.42,u_dark)*smoothstep(0.,1.,u_on));
      c=mix(c,b,ba);a=mix(a,1.,ba);}
    float ca=FILL(cd);if(ca>0.){vec2 g=grad(q);
      // a moulded radius, then a fine step set in from the edge
      float R=3.4,t=clamp(1.+cd/R,0.,1.);float tilt=t*t*.95;float st=cd+5.;tilt+=(groove(st+.45,.42)-groove(st-.45,.42))*.42*fine;vec2 nn=g*tilt;vec3 n=normalize(vec3(nn,sqrt(max(.04,1.-dot(nn,nn)))));
      float ao=1.-.16*smoothstep(2.,13.,q.y);ao*=1.-.16*groove(st,.8)*fine;c=mix(c,stone(n,ao),ca);
      // a crisp line where the softbox meets the radius
      float y=n.y;c+=mix(vec3(.16),vec3(.085,.093,.115),u_dark)*groove(y+.52,.16)*ca*(.6+.4*smoothstep(120.,-120.,q.x));
      // colour from the shell lands on the rail and the inside of the posts
      float fall=exp(-max(q.y,0.)/4.5)*exp(-pow(max(ax-92.,0.)/6.,2.))+.8*exp(-max(ax-99.,0.)/2.4)*smoothstep(-30.,-12.,q.y)*smoothstep(6.,-2.,q.y);c=mix(c,u_body*mix(1.6,1.1,u_dark),fall*u_near*mix(.34,.30,u_dark)*ca);
      // latches ride in a cut slot, down when the cartridge is home
      vec2 lq=vec2(ax-111.5,q.y+7.);float sd=box(lq,vec2(1.9,11.),1.9);c*=1.-.35*(1.-smoothstep(0.,1.3,sd))*(1.-FILL(sd))*smoothstep(8.,-10.,lq.y);c+=alb*.35*groove(sd-.35,.4)*smoothstep(2.,10.,lq.y)*ca;
      vec3 hole=mix(vec3(.10,.115,.14),vec3(.004,.005,.006),u_dark)*mix(.5,1.5,smoothstep(-10.,10.,lq.y));c=mix(c,hole,FILL(sd));
      vec2 tq=lq-vec2(0.,-7.+14.*clamp(u_seat*.5,0.,1.));float td=box(tq,vec2(2.6,3.9),1.5);c*=1.-.5*(1.-smoothstep(0.,1.8,box(tq-vec2(.3,1.1),vec2(2.6,3.9),1.5)))*(1.-FILL(td));
      vec3 m=metal(vec2(tq.x/2.9*.8,clamp(tq.y/3.9,-1.,1.)));m*=1.-.55*groove(abs(abs(tq.y)-.0)-1.0,.28)*step(abs(tq.x),1.7);m*=1.-.4*smoothstep(-.7,0.,td);c=mix(c,m,FILL(td));
      a=mix(a,1.,ca);}
  }
  vec3 o=enc(c)+(hash(sp)-.5)/255.;outc=vec4(clamp(o*a,0.,a),a);}
