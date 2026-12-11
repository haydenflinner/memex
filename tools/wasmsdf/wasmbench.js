// node tools/wasmsdf/wasmbench.js <url>: open the bench page in the e2e
// headless Chrome and print window.result. Run from host/web.
import { Driver } from '../../host/web/e2e/drive.js';
const d = await Driver.launch();
try {
  await d.navigate(process.argv[2]);
  const r = await d.waitFor('window.result && JSON.stringify(window.result)', { timeout: 240000 });
  console.log(JSON.stringify(JSON.parse(r), null, 1));
} finally { await d.close(); }
