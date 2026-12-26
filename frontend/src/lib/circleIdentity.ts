export const CIRCLE_FAMILIES = ['orb', 'halo', 'field'] as const
export type CircleFamily = typeof CIRCLE_FAMILIES[number]
export function hash(id: string) { let h=2166136261; for(const c of id){h^=c.charCodeAt(0);h=Math.imul(h,16777619)} return h>>>0 }
/** Every Circle is a dithered body. (Hashing by 4 first keeps the marks Circles already had.) */
export function circleFamily(id: string): CircleFamily {
 const n=hash(id)
 return (['halo','field','orb'] as const)[n%4]??CIRCLE_FAMILIES[n%3]
}
type Parameters = ReturnType<typeof derive>
let known: [string, Parameters] | null = null
/** The shape an id stands for. Drawing asks once per cell, so the last answer is kept. */
export function parameters(id: string): Parameters {
 if(known?.[0]!==id)known=[id,derive(id)]
 return known![1]
}
function derive(id: string) {const h=hash('circle-'+id);return {sides:[4,6,8][(h>>>2)%3],inner:[3,4,6][(h>>>4)%3],frame:(h>>>8)%3,core:(h>>>12)%3,phase:((h>>>16)%8)*Math.PI/8,links:(h>>>21)%2,offset:(h>>>23)%2}}
export function drawCircleMark(ctx: CanvasRenderingContext2D,x: number,y: number,r: number,id: string,family: CircleFamily,color: string,trace=1,turn=0){
 const p=parameters(id);
 ctx.save();ctx.translate(x,y);ctx.strokeStyle=color;ctx.fillStyle=ctx.strokeStyle;ctx.lineWidth=Math.max(.8,r/65);ctx.lineJoin='round';
  const bayer=[0,8,2,10,12,4,14,6,3,11,1,9,15,7,13,5];
  const phase=p.phase+turn;const grain=2/64;
  for(let iy=0;iy<64;iy++)for(let ix=0;ix<64;ix++){
   const u=(ix-31.5)*grain,v=(iy-31.5)*grain,rr=Math.hypot(u,v),a=Math.atan2(v,u);let density=0;
   if(family==='halo'){
    const radius=.64+(p.core-1)*.05;
    density=Math.exp(-Math.pow((rr-radius)/.095,2))*(.55+.32*Math.cos(a-phase));
    if(p.frame===1)density+=Math.exp(-Math.pow((rr-.88)/.025,2))*.6;
    if(p.frame===2)density+=Math.exp(-Math.pow((rr-.35)/.04,2))*.7;
    const gap=Math.abs(Math.atan2(Math.sin(a-phase),Math.cos(a-phase)));
    if(gap<.16+p.offset*.1&&rr>.5)density*=.15;
    if((a+Math.PI)/(Math.PI*2)>trace)density*=.1;
   }else if(family==='field'){
    const lobes=p.inner;const outline=.72+.11*Math.cos(a*lobes+phase)+.04*Math.sin(a*2-phase);
    const xx=u-Math.cos(phase)*.15,yy=v-Math.sin(phase)*.15;
    density=Math.max(0,1-rr/outline)*(.5+.4*Math.sin(xx*5+yy*3+phase)**2);
    density+=.2*Math.exp(-(xx*xx+yy*yy)/.08);density*=trace;
   }else if(rr<.81){
    const nx=u/.81,ny=v/.81,nz=Math.sqrt(Math.max(0,1-nx*nx-ny*ny));
    const lx=Math.cos(phase)*.65,ly=Math.sin(phase)*.65,lz=.85;
    const light=Math.max(0,(nx*lx+ny*ly+nz*lz)/Math.hypot(lx,ly,lz));
    density=(.08+.88*(1-light)**1.3)*trace;
    if(p.core===1&&Math.abs(v*.7+u*.5)<.055)density*=.3;
    if(p.core===2&&Math.abs(v*.55-u*.7)<.035)density=Math.min(1,density+.35);
   }
   if(density>(bayer[(iy%4)*4+ix%4]+.5)/16)ctx.fillRect(u*r,v*r,Math.max(.6,r*grain*.82),Math.max(.6,r*grain*.82));
  }
  if(family==='halo'){ctx.beginPath();ctx.arc(0,0,r*.23,0,Math.PI*2*trace);ctx.stroke();ctx.beginPath();ctx.arc(Math.cos(phase)*r*.88,Math.sin(phase)*r*.88,Math.max(1.4,r*.035),0,Math.PI*2);ctx.fill()}
  ctx.restore();
}

/** Ink density in [0, 1] of a Circle's dithered body at (u, v), both in [-1, 1]: the same shapes `drawCircleMark` prints. */
export function circleDensity(id: string, family: CircleFamily, u: number, v: number, turn = 0): number {
 const p=parameters(id),phase=p.phase+turn,rr=Math.hypot(u,v),a=Math.atan2(v,u)
 if(family==='halo'){
  const gap=Math.abs(Math.atan2(Math.sin(a-phase),Math.cos(a-phase)))
  let d=Math.exp(-(((rr-(.64+(p.core-1)*.05))/.095)**2))*(.55+.32*Math.cos(a-phase))
  if(p.frame===1)d+=Math.exp(-(((rr-.88)/.025)**2))*.6
  if(p.frame===2)d+=Math.exp(-(((rr-.35)/.04)**2))*.7
  if(gap<.16+p.offset*.1&&rr>.5)d*=.15
  if(Math.abs(rr-.23)<.022||Math.hypot(u-Math.cos(phase)*.88,v-Math.sin(phase)*.88)<.05)d=1
  return Math.min(1,d)
 }
 if(family==='field'){
  const outline=.72+.11*Math.cos(a*p.inner+phase)+.04*Math.sin(a*2-phase),xx=u-Math.cos(phase)*.15,yy=v-Math.sin(phase)*.15
  return Math.min(1,Math.max(0,1-rr/outline)*(.5+.4*Math.sin(xx*5+yy*3+phase)**2)+.2*Math.exp(-(xx*xx+yy*yy)/.08))
 }
 if(rr>=.81)return 0
 const nx=u/.81,ny=v/.81,nz=Math.sqrt(Math.max(0,1-nx*nx-ny*ny)),lx=Math.cos(phase)*.65,ly=Math.sin(phase)*.65,lz=.85
 const light=Math.max(0,(nx*lx+ny*ly+nz*lz)/Math.hypot(lx,ly,lz))
 let d=.08+.88*(1-light)**1.3
 if(p.core===1&&Math.abs(v*.7+u*.5)<.055)d*=.3
 if(p.core===2&&Math.abs(v*.55-u*.7)<.035)d=Math.min(1,d+.35)
 return d
}
