// A link with terms, end to end. The scenario is a Nina page:
// e2e/scenes/send-terms.lina. This file gives it a script name and
// gives tracey its markers. The runner fails when these markers and
// the scene's `verifies` list differ.
//
// r[verify invite.terms] r[verify invite.terms.ask] r[verify invite.terms.says]
// r[verify invite.terms.stay] r[verify invite.terms.watch]
//
//     ../../tools/build-lock node e2e/scene_send_terms_try.js
import { main } from './scene_run.js';

await main('scenes/send-terms.lina', { stub: import.meta.url });
