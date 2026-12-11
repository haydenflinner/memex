#!/usr/bin/env node
// Generic faithful PDF text extraction for prose imports: baseline rhythm
// decides soft wraps versus paragraph breaks, and a dangling sentence may
// continue across a page turn. Emits JSON with page spans plus a plain text
// normalization for diffing. This is the CLI half of the same contract as
// src/app/importpdf.ts softPdfBreak; the Nina-page half is the bridge `import` op.
import fs from 'node:fs';
import * as pdfjs from '../node_modules/pdfjs-dist/legacy/build/pdf.mjs';

const [file, outJson, outTxt] = process.argv.slice(2);
if (!file) throw new Error('usage: extract-pdf-paragraphs.mjs input.pdf [out.json out.txt]');
const bytes = new Uint8Array(fs.readFileSync(file));
const doc = await pdfjs.getDocument({ data: bytes, useWorkerFetch: false, isEvalSupported: false, disableFontFace: true }).promise;
const lines=[];
for(let p=1;p<=doc.numPages;p++){
  const pg=await doc.getPage(p); const tc=await pg.getTextContent();
  const its=[];
  for(const it of tc.items){ const t=(it.str??'').replace(/\s+/g,' ').trim(); if(t) its.push({text:t,x:it.transform[4],y:it.transform[5],page:p}); }
  its.sort((a,b)=>b.y-a.y||a.x-b.x); lines.push(...its);
}
const byPage=new Map();
for(const l of lines){ if(!byPage.has(l.page)) byPage.set(l.page,[]); byPage.get(l.page).push(l); }
const pitch=new Map();
for(const [p,ls] of byPage){
  const ds=[]; for(let i=1;i<ls.length;i++){const d=ls[i-1].y-ls[i].y; if(d>4&&d<80) ds.push(d)}
  ds.sort((a,b)=>a-b); if(ds.length)pitch.set(p,ds[Math.floor(ds.length/2)]);
}
const terminal=/[.!?…:;]["'”’)\]]*$/;
const paras=[]; let cur=null;
function flush(){ if(cur&&cur.text.trim()) paras.push({...cur,text:cur.text.trim()}); cur=null; }
for(const l of lines){
  if(!cur){cur={text:l.text,page:l.page,endPage:l.page,lines:1};continue}
  const prevEnd=cur.text.trim();
  let para=false;
  if(l.page===cur.endPage){
    const p=pitch.get(l.page)??0;
    // Use the last line's y within the paragraph, not the first.
    const gap=(cur.lastY??cur.y??0)-l.y;
    para=p&&gap>p*1.45;
  } else {
    const open=!terminal.test(prevEnd);
    const cont=/^[a-z,;:.!?)\]…—-]/.test(l.text.trim());
    para=!(open&&cont);
  }
  if(para){flush()}
  if(!cur)cur={text:l.text,page:l.page,endPage:l.page,lines:1,lastY:l.y};
  else{
    const hyph=/[^\s]-$/.test(cur.text.trim());
    cur.text+=(hyph?'':' ')+l.text; cur.endPage=l.page; cur.lines++; cur.lastY=l.y;
  }
}
flush();
const out={file,pages:doc.numPages,paragraphs:paras};
if(outJson)fs.writeFileSync(outJson,JSON.stringify(out,null,1));
if(outTxt)fs.writeFileSync(outTxt,paras.map((p,i)=>`[${i+1}@${p.page}${p.endPage===p.page?'':'-'+p.endPage}] ${p.text}`).join('\n\n')+'\n');
console.log(JSON.stringify({paragraphs:paras.length,pages:doc.numPages,chars:paras.reduce((n,p)=>n+p.text.length,0)}));
