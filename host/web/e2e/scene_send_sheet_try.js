// The send sheet end to end, on a desktop and on a phone. The scenario
// is a Nina page: e2e/scenes/send-sheet.lina. This file gives it a
// script name and gives tracey its markers. The runner fails when
// these markers and the scene's `verifies` list differ.
//
// r[verify send.sheet] r[verify send.sheet.phone] r[verify send.act]
// r[verify send.audience.line] r[verify send.release.ask]
// r[verify send.arrive.wait] r[verify send.arrive.tray] r[verify send.arrive.says]
// r[verify send.arrive.accept] r[verify send.arrive.decline]
// r[verify send.circle] r[verify send.circle.note] r[verify send.takeback]
// r[verify send.private-at-birth]
//
//     ../../tools/build-lock node e2e/scene_send_sheet_try.js
import { main } from './scene_run.js';

await main('scenes/send-sheet.lina', { stub: import.meta.url });
