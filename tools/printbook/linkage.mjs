// Pin-ready linkage for Print This Book. The QR target is data, not baked
// into the book generator; when pinprov lands, PRINTBOOK_PIN drops in here.
import { writeFileSync, copyFileSync, mkdirSync, readdirSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join } from 'node:path';

const require = createRequire(new URL('../../host/web/package.json', import.meta.url));
const QRCode = require('qrcode');
const root = new URL('../../', import.meta.url).pathname;
const page = process.env.PRINTBOOK_PAGE || 'https://nina.family/nina/printbook/print-this-book';
const pin = process.env.PRINTBOOK_PIN || '';
const payload = pin ? `${page}#?pin=${pin}` : page;
const svg = await QRCode.toString(payload, { type: 'svg', margin: 1, width: 256, color: { dark: '#111111', light: '#ffffff' } });
writeFileSync(join(root, 'tools/printbook/out/assets/printbook-qr.svg'), svg);
const pub = join(root, 'host/web/public/printbook');
mkdirSync(pub, { recursive: true });
for (const f of readdirSync(join(root, 'tools/printbook/out/stl'))) {
  if (f.endsWith('.stl')) copyFileSync(join(root, 'tools/printbook/out/stl', f), join(pub, f));
}
for (const f of readdirSync(join(root, 'tools/printbook/out/assets'))) {
  if (/^(folding-jig|awl-cradle|corner-trim-guide|printbook-qr)\.svg$/.test(f)) {
    copyFileSync(join(root, 'tools/printbook/out/assets', f), join(pub, f));
  }
}
writeFileSync(join(root, 'tools/printbook/out/linkage.json'), JSON.stringify({
  page,
  payload,
  pin: pin || null,
  pinState: pin ? 'pinned' : 'pinprov-ready-unpinned',
  urlShape: 'https://nina.family/nina/<owner/page>#?pin=<v1-token>',
}, null, 2) + '\n');
console.log(pin ? 'printbook linkage: pinned QR written' : 'printbook linkage: live-page QR written; pin slot is pending');
