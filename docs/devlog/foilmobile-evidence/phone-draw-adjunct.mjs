import { readFileSync, writeFileSync } from 'node:fs';
const PORT=7462, evdir='/Users/wow/orca/workspaces/dsa/foilmobile-desk/docs/devlog/foilmobile-evidence';
const post=async(p,b)=>{const r=await fetch(`http://127.0.0.1:${PORT}${p}`,{method:'POST',body:b});return r.json()};
const ev=async(s)=>{const r=await post('/eval',s);if(r.error)throw new Error(r.error);return r.value};
const cdp=async(method,params={})=>(await post('/cdp',JSON.stringify({method,params}))).value;
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
async function touch(type,pts){await cdp('Input.dispatchTouchEvent',{type,touchPoints:pts.map((p,i)=>({x:p[0],y:p[1],id:i+1,force:p[2]??.5,radiusX:3,radiusY:3}))})}
async function tap(x,y){await touch('touchStart',[[x,y]]);await sleep(45);await touch('touchEnd',[]);await sleep(260)}
async function tapSel(sel){const i=await ev(`return (()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e)return null;const r=e.getBoundingClientRect();return {x:r.left+r.width/2,y:r.top+r.height/2}})()`);if(!i)throw new Error('missing '+sel);await tap(i.x,i.y)}
async function wait(expr){for(let i=0;i<100;i++){try{if(await ev(expr))return}catch{}await sleep(150)}throw new Error('timeout '+expr)}
async function shot(name){await fetch(`http://127.0.0.1:${PORT}/shot?out=${encodeURIComponent(evdir+'/'+name+'.png')}`)}
async function probe(){return ev(`return {mobile:__lit.mobile,mode:__lit.mode,tool:__lit.tool,editLocked:__lit.editLocked,phoneflow:!!document.querySelector('.cards.phoneflow'),strokes:__lit.doc.strokes().length,status:__lit.status,rail:!!document.querySelector('.chromeedge')}`)}
const out=[];
const rec=(kind,name,data)=>{out.push({kind,name,at:new Date().toISOString(),...data});console.log(kind,name,data)};
await cdp('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:2,mobile:true,screenWidth:390,screenHeight:844});
await cdp('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:5});
await cdp('Emulation.setEmulatedMedia',{features:[{name:'pointer',value:'coarse'},{name:'hover',value:'none'}]});
await ev(`for(const k of ['literate:edit-chrome','literate:mobile-edit','literate:lens','literate:toolbar','literate:keys','literate:flow-view','literate:chrome'])localStorage.removeItem(k);1`);
await ev(`(()=>{const ss=__lit.doc?.strokes()??[];const ids=ss.slice(115).map(s=>s.id);if(ids.length)__lit.doc.deleteStrokes(ids);__lit.doc?.dirty();return ids.length})()`);
await sleep(1200);await cdp('Page.reload',{ignoreCache:true});await wait('!!(window.__lit&&__lit.doc&&__lit.doc.name&&__lit.doc.name()==="foilboard")');await sleep(900);
rec('probe','phone-adjunct-reader',await probe());
await tapSel('.phonereaderbtn');await tapSel('.premake');await tapSel('.peggo');await sleep(1200);
rec('probe','phone-adjunct-editing',await probe());
await tapSel('.chromeedge');await sleep(450);await tapSel('button[title^="draw ink"]');await sleep(250);
const before=await ev('return __lit.doc.strokes().length');
await touch('touchStart',[[35,620,.22]]);
for(let i=1;i<=15;i++){await touch('touchMove',[[35+i*9,620-Math.sin(i/15*Math.PI)*115,.22+i*.035]]);await sleep(18)}
await touch('touchEnd',[]);await sleep(700);
const after=await ev('return __lit.doc.strokes().length');
const last=await ev(`return (()=>{const s=__lit.doc.strokes().at(-1);return s&&{n:s.points.length,first:s.points.slice(0,5),last:s.points.slice(-4),color:s.color,size:s.size,brush:s.brush}})()`);
rec('drawing-touch-left-strip','phone',{before,after,added:after-before,lastStroke:last,input:'trusted CDP touch drag from x=35 to x=170 at y≈620, left of the open tools rail'});
await shot('phone-10-touch-left-strip');rec('screenshot','phone-10-touch-left-strip',{file:'docs/devlog/foilmobile-evidence/phone-10-touch-left-strip.png'});
rec('probe','phone-adjunct-after-draw',await probe());
const file=evdir+'/foilmobile-evidence.json';const all=JSON.parse(readFileSync(file,'utf8'));all.push(...out);writeFileSync(file,JSON.stringify(all,null,2));
