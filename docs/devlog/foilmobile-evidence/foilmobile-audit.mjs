import { writeFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
const PORT=7462;
const root='/Users/wow/orca/workspaces/dsa/foilmobile-desk';
const evdir=join(root,'docs/devlog/foilmobile-evidence');
mkdirSync(evdir,{recursive:true});
const evidence=[];
const post=async(path,body)=>{const r=await fetch(`http://127.0.0.1:${PORT}${path}`,{method:'POST',body});const t=await r.text();try{return JSON.parse(t)}catch{return {raw:t}}};
const cdp=async(method,params={})=>{const r=await post('/cdp',JSON.stringify({method,params}));if(r.error)throw new Error(method+': '+r.error);return r.value};
const evaljs=async(src)=>{const r=await post('/eval',src);if(r.error)throw new Error(r.error+'\n'+src.slice(0,250));return r.value};
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
const rec=(kind,name,data={})=>{const x={kind,name,at:new Date().toISOString(),...data};evidence.push(x);console.log('•',name);return x};
async function shot(name){const out=join(evdir,name+'.png');const r=await fetch(`http://127.0.0.1:${PORT}/shot?out=${encodeURIComponent(out)}`);const j=await r.json();if(j.error)throw new Error(j.error);rec('screenshot',name,{file:'docs/devlog/foilmobile-evidence/'+name+'.png'});}
async function probe(name,extra=''){
 const src=`return (()=>{ const R=(e)=>{if(!e)return null;const r=e.getBoundingClientRect();return {x:+r.x.toFixed(1),y:+r.y.toFixed(1),w:+r.width.toFixed(1),h:+r.height.toFixed(1),bottom:+r.bottom.toFixed(1),right:+r.right.toFixed(1)}}; const q=(s)=>document.querySelector(s); const qa=(s)=>[...document.querySelectorAll(s)]; const flow=q('.cards.phoneflow'); const ink=qa('.inkblob').map(R); const cards=__lit.cards.filter(c=>!['eye','paper'].includes(c.kind)).map(c=>{const e=document.querySelector('[data-card-id="'+c.id+'"]'); const cs=e&&getComputedStyle(e); const chart=e&&e.querySelector('.chartfig'); const svg=e&&e.querySelector('.chartfig svg,.chartfig .uplot'); const cm=e&&e.querySelector('.cm-content'); const pre=e&&e.querySelector('pre'); const txt=(e?.innerText||'').replace(/\\s+/g,' ').slice(0,120); return {kind:c.kind,plane:{x:c.x,y:c.y,w:c.w,h:c.h},rect:R(e),zoom:cs?.zoom,fontSize:cs?.fontSize,cardText:txt,chartRect:R(chart),chartSvgRect:R(svg),cmScroll:cm?{client:cm.clientWidth,scroll:cm.scrollWidth}:null,preScroll:pre?{client:pre.clientWidth,scroll:pre.scrollWidth}:null}; }); const minText=qa('.card *').filter(e=>e.childElementCount===0&&(e.innerText||'').trim()).slice(0,700).map(e=>{const cs=getComputedStyle(e);return {tag:e.tagName,cls:e.className&&String(e.className).slice(0,40),fs:+cs.fontSize.replace('px',''),text:e.innerText.trim().slice(0,40),rect:R(e)}}).filter(x=>x.rect&&x.rect.w>0&&x.rect.h>0).sort((a,b)=>a.fs-b.fs).slice(0,15); ${extra}; return {url:location.href,inner:{w:innerWidth,h:innerHeight,dsf:devicePixelRatio},media:{coarse:matchMedia('(pointer: coarse)').matches,mobileMq:matchMedia('(max-width: 640px), (pointer: coarse) and (max-width: 1024px)').matches},app:{mobile:__lit.mobile,showCode:__lit.showCode,mode:__lit.mode,tool:__lit.tool,status:__lit.status,editLocked:__lit.editLocked,readOnly:__lit.doc?.readOnly??null},dom:{phoneflow:!!flow,flowScroll:flow?{top:+flow.scrollTop.toFixed(1),height:flow.clientHeight,scrollHeight:flow.scrollHeight,width:flow.clientWidth,scrollWidth:flow.scrollWidth}:null,readerBtn:R(q('.phonereaderbtn')),menu:R(q('.phonemenu,.phoneeditguide')),flowToggle:R(q('.flowtoggle')),chromeEdge:R(q('.chromeedge')),rail:R(q('aside.rail,.chrome-rail,aside')),quickcap:R(q('.quickcap')),joincap:R(q('.joincap')),addcell:R(q('.addcellbtn')),inkblobs:ink,inkblobCount:ink.length,strokes:__lit.doc?.strokes().length??null,cards},minText}; })()`;
 const v=await evaljs(src);rec('probe',name,{measurements:v});return v;
}
async function waitFor(expr,ms=30000){const t=Date.now();for(;;){try{if(await evaljs(expr))return}catch{}if(Date.now()-t>ms)throw new Error('timeout '+expr);await sleep(120)}}
async function reloadWait(){await cdp('Page.reload',{ignoreCache:true});await waitFor('!!(window.__lit && __lit.cards !== undefined)',120000);await waitFor('!!__lit.doc && __lit.doc.name && __lit.doc.name()==="foilboard"',30000);await sleep(900)}
async function formfactor(name,w,h,dsf=2){
 await cdp('Emulation.setDeviceMetricsOverride',{width:w,height:h,deviceScaleFactor:dsf,mobile:true,screenWidth:w,screenHeight:h});
 await cdp('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:5});
 await cdp('Emulation.setEmulatedMedia',{features:[{name:'pointer',value:'coarse'},{name:'hover',value:'none'}]});
 await evaljs(`for(const k of ['literate:edit-chrome','literate:mobile-edit','literate:lens','literate:toolbar','literate:keys','literate:flow-view','literate:chrome'])localStorage.removeItem(k);1`);
 await evaljs(`(()=>{const ss=__lit.doc?.strokes()??[];const ids=ss.slice(115).map(s=>s.id);if(ids.length)__lit.doc.deleteStrokes(ids);__lit.doc?.dirty();return ids.length})()`);
 await sleep(1200);
 await reloadWait();rec('formfactor',name,{viewport:{w,h,dsf},scope:'desktop Chrome mobile emulation with trusted CDP touch input'});
}
async function touch(type,pts){await cdp('Input.dispatchTouchEvent',{type,touchPoints:pts.map((p,i)=>({x:p[0],y:p[1],id:i+1,force:p[2]??0.5,radiusX:3,radiusY:3}))})}
async function tap(x,y){await touch('touchStart',[[x,y]]);await sleep(45);await touch('touchEnd',[]);await sleep(220)}
async function drag(x0,y0,x1,y1,steps=9,force=0.5){await touch('touchStart',[[x0,y0,force]]);for(let i=1;i<=steps;i++){const x=x0+(x1-x0)*i/steps,y=y0+(y1-y0)*i/steps;await touch('touchMove',[[x,y,force]]);await sleep(18)}await touch('touchEnd',[]);await sleep(430)}
async function selInfo(sel){return evaljs(`return (()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e)return null;const r=e.getBoundingClientRect();const x=r.left+r.width/2,y=r.top+r.height/2;const h=document.elementFromPoint(x,y);return {rect:{x:r.x,y:r.y,w:r.width,h:r.height},cx:x,cy:y,hit:h&&(h.outerHTML||h.tagName).slice(0,180),ok:!!h&&(h===e||e.contains(h)||h.closest(${JSON.stringify(sel)})===e),text:e.innerText||e.getAttribute('aria-label')||e.getAttribute('title')||''}})()`)}
async function tapSel(sel,label){const info=await selInfo(sel);if(!info){rec('tap-missing',label,{selector:sel});return false}if(!info.ok){rec('tap-occluded',label,{selector:sel,info});return false}await tap(info.cx,info.cy);rec('tap',label,{selector:sel,info});return true}
async function strokesNow(){return evaljs('return __lit.doc.strokes().length')}
async function lastStroke(){return evaljs(`return (()=>{const s=__lit.doc.strokes().at(-1);return s&&{n:s.points.length,first:s.points.slice(0,6),last:s.points.slice(-4),color:s.color,size:s.size,brush:s.brush}})()`)}
async function readingAudit(ff){
 await probe(ff+'-reader-top');
 await shot(ff+'-01-column-top');
 // real swipes through the column: count and capture where they land
 const sw=[];
 for(let i=0;i<7;i++){const before=await evaljs(`return document.querySelector('.cards.phoneflow')?.scrollTop??0`);await drag(330,720,70,180,8);const after=await evaljs(`return document.querySelector('.cards.phoneflow')?.scrollTop??0`);sw.push({before,after,delta:after-before});}
 rec('touch-scrolls',ff+'-column-seven-swipes',{swipes:sw});
 await shot(ff+'-02-column-after-swipes');
 await probe(ff+'-column-after-swipes');
 await tapSel('.phonereaderbtn','open page menu');
 await probe(ff+'-menu-open');
 await shot(ff+'-03-page-menu');
 // inspect/switch sheet through the same menu
 const sheetOk=await tapSel('.prseg[data-view="sheet"]','switch to sheet');
 await sleep(700);
 await probe(ff+'-sheet-after-menu');
 await shot(ff+'-04-sheet');
 rec('menu-sheet-switch',ff,{ok:sheetOk});
 // return to column for artifact reading measurements
 await tapSel('.phonereaderbtn','reopen page menu');
 await tapSel('.prseg[data-view="column"]','switch back to column');
 await sleep(600);
 // Scroll directly to each artifact only for measurement; interaction evidence above is by touch.
 const kinds=['data','code','chart','prose'];
 for(const kind of kinds){
   await evaljs(`return (()=>{const c=__lit.cards.find(c=>c.kind==='${kind}');const e=c&&document.querySelector('[data-card-id="'+c.id+'"]');if(e)e.scrollIntoView({block:'center'});return !!e})()`);
   await sleep(350);await probe(ff+'-artifact-'+kind);await shot(ff+'-artifact-'+kind);
 }
}
async function creationAudit(ff){
 // Naive drawing in the reader state, from the top of the column.
 await evaljs("document.querySelector('.cards.phoneflow')?.scrollTo({top:0});1");await sleep(350);
 let p=await probe(ff+'-before-naive-draw');
 let n0=await strokesNow();
 const cardBefore=p.dom.cards[0]?.rect;
 await drag(90,700,330,500,10,0.52);
 let n1=await strokesNow();
 let p1=await probe(ff+'-after-naive-draw');
 rec('drawing-naive-reader',ff,{before:n0,after:n1,added:n1-n0,flowScrollBefore:p.dom.flowScroll,flowScrollAfter:p1.dom.flowScroll,cardBefore,cardAfter:p1.dom.cards[0]?.rect});
 await shot(ff+'-05-after-naive-touch-drag');
 // Guided entry into editing, by real taps.
 await tapSel('.phonereaderbtn','open menu for editing');
 await tapSel('.premake','tap Make changes');
 await probe(ff+'-edit-guide');
 await shot(ff+'-06-edit-guide');
 const go=await tapSel('.peggo','confirm Start editing');
 await sleep(1300);
 await probe(ff+'-editing-initial');
 await shot(ff+'-07-editing-initial');
 // In the editing sheet, a touch drag with the default cursor tool.
 p=await probe(ff+'-before-cursor-drag');n0=await strokesNow();
 const beforeRect=p.dom.cards.find(c=>c.kind==='data')?.rect;
 await drag(310,650,120,300,10,0.55);
 n1=await strokesNow();p1=await probe(ff+'-after-cursor-drag');
 rec('drawing-default-cursor',ff,{before:n0,after:n1,added:n1-n0,dataRectBefore:beforeRect,dataRectAfter:p1.dom.cards.find(c=>c.kind==='data')?.rect,confirmed:go});
 // Open the rail and pick the ink tool, both real taps.
 await tapSel('.chromeedge','open tools rail');
 await sleep(400);await shot(ff+'-08-tools-rail');await probe(ff+'-tools-rail');
 const drawok=await tapSel('button[title^="draw ink"]','pick draw ink tool');
 await sleep(250);
 // Draw a stroke with trusted touch. Use a force gradient as far as CDP touch can express it.
 n0=await strokesNow();
 await touch('touchStart',[[282,640,0.22]]);
 for(let i=1;i<=13;i++){await touch('touchMove',[[282+i*5,640-Math.sin(i/13*Math.PI)*100,0.22+i*0.04]]);await sleep(18)}
 await touch('touchEnd',[]);await sleep(650);
 n1=await strokesNow();const last=await lastStroke();
 rec('drawing-touch-after-tool',ff,{drawToolTap:drawok,before:n0,after:n1,added:n1-n0,lastStroke:last});
 await probe(ff+'-after-touch-ink');await shot(ff+'-09-after-touch-ink');
}
try{
 await formfactor('phone',390,844,2);
 await readingAudit('phone');
 await creationAudit('phone');
 await formfactor('tablet',820,1180,2);
 await readingAudit('tablet');
 await creationAudit('tablet');
}catch(e){
 rec('audit-error','fatal',{message:e.message,stack:String(e.stack).slice(0,1200)});
 console.error(e);
}finally{
 writeFileSync(join(evdir,'foilmobile-evidence.json'),JSON.stringify(evidence,null,2));
 console.log('evidence',join(evdir,'foilmobile-evidence.json'),evidence.length,'entries');
}
