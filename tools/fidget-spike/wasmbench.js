import { Driver } from '../../host/web/e2e/drive.js';
const d = await Driver.launch();
try {
  await d.navigate(process.argv[2]);
  const r = await d.waitFor('window.result && JSON.stringify(window.result)', { timeout: 120000 });
  console.log(JSON.stringify(JSON.parse(r), null, 1));
} finally { await d.close(); }
