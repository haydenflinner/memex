#!/usr/bin/env node
// Nina-side tape driver for the paperbot proof gate. It runs the real
// paperbot control law/plant in the wasm engine, with only input acquisition
// adapted: the gamepad dead-zone branch is made unconditional so the frozen
// scalar tape is the exact position stream. This is deterministic engine
// trajectory evidence, not browser-visible or hardware latency evidence.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
const here=path.dirname(fileURLToPath(import.meta.url));
const repo=path.resolve(here,'../..');
const tape=JSON.parse(fs.readFileSync(path.join(here,'results/paperbot-proof-input-tape-v1.json'),'utf8'));
const out=path.join(here,'results/paperbot-nina-tape-2026-12-05.raw.ndjson');
const summaryOut=path.join(here,'results/paperbot-nina-tape-2026-12-05.json');
let src=fs.readFileSync(path.join(repo,'host/web/games/paperbot.lina'),'utf8');
const old='if lx.abs() > 0.08 { w.knob = (lx + 1.0) / 2.0; }';
if(!src.includes(old)) throw new Error('paperbot gamepad input shape changed; tape adapter must be re-audited');
src=src.replace(old,'w.knob = (lx + 1.0) / 2.0;');
// Direct PageHandle has no page-include resolver. Inline only the exact
// game-kit helpers paperbot uses; control law, endpoint, perception and
// plant remain the page's own code. This shim is part of the adapter and
// is recorded in the artifact.
src=src.replace('use "game-kit";', `const G_DIM = "#94a3b8";
const G_INK = "#e2e8f0";
fn round_to(v: float, places: int) -> float { let k = 10.0.pow(places.to_float()); (v * k).round() / k }
fn mouse_world(inp: Input) -> (px↔, px↕) { game::to_world(inp.mouse_x, inp.mouse_y) }
fn game_loop<W>(world: W, tick: (W, Input, [Ev]) -> W, draw: (W) -> ()) {\n    let w = world;\n    while !game::quitting() {\n        w = tick(w, game::input(), game::events());\n        if !game::nodrawing() { draw(w); }\n        game::yield_frame();\n    }\n}\n`);
const wasmDir=path.join(repo,'host/wasm/pkg');
const { initSync, PageHandle }=await import(pathToFileURL(path.join(wasmDir,'literate_wasm.js')).href);
initSync({module:fs.readFileSync(path.join(wasmDir,'literate_wasm_bg.wasm'))});
const page=PageHandle.bare();
page.gameStartAt(0,src,null);
const rows=[];
for(const [i,tr] of tape.rows.entries()){
  const input=JSON.stringify({held:[],mouseX:0,mouseY:0,mouseDown:false,dt:0.02,pads:[{lx:tr.target,ly:0,rx:0,ry:0,lt:0,rt:0,buttons:[]}],events:[]});
  const rep=JSON.parse(page.gameFrameAt(0,input,null));
  if(rep.error) throw new Error(`frame ${i+1}: ${rep.error}`);
  const frame=i+1;
  const paths=JSON.stringify(['w.t','w.knob','w.obs.t','w.obs.knob','w.bot.x','w.bot.v','w.bot.last_seq','w.cmd_seq',`w.journal.frame=${frame}.cmd_v`]);
  const v=Array.from(page.gameSample(0,paths));
  rows.push({frame,t:v[0],knob:v[1],obs_t:v[2],target:v[3],x:v[4],bot_v:v[5],seq:v[7],cmd_v:v[8]});
}
fs.writeFileSync(out,rows.map(r=>JSON.stringify(r)).join('\n')+'\n');
const summary={artifact:'paperbot-nina-tape-2026-12-05',harness:'tools/wpilibbench/run-paperbot-nina-tape.mjs',rows:rows.length,rowsExpected:tape.rows.length,complete:rows.length===tape.rows.length,inputAdapter:'gamepad dead-zone branch made unconditional; game-kit round_to/palette/mouse_world helpers inlined because direct PageHandle has no include resolver; control law, endpoint, perception and plant unchanged',caveats:['direct wasm engine trajectory only','not browser-visible timing','not hardware or effect-port transport evidence']};
fs.writeFileSync(summaryOut,JSON.stringify(summary,null,2)+'\n');
console.log(JSON.stringify(summary,null,2));
