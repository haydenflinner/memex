// node test/settings.test.ts. H12: device settings as data. One schema
// reads and writes every preference, never throws, parses each type, and
// a page's `settings` meta overrides only the rows marked `page`. The
// user's lenses come from the `lenses` setting.
// r[verify app.settings.schema]
// r[verify app.settings.read]
// r[verify app.settings.page]
// r[verify app.settings.lens]
// r[verify app.theme.page]
const store = new Map<string, string>();
(globalThis as { localStorage?: unknown }).localStorage = {
    getItem: (k: string) => store.get(k) ?? null,
    setItem: (k: string, v: string) => void store.set(k, String(v)),
    removeItem: (k: string) => void store.delete(k),
};
const S = await import('../src/app/settings.ts');
let fails = 0;
const ok = (name: string, cond: boolean, detail = '') => {
    console.log(`${cond ? 'ok  ' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) fails++;
};

ok('defaults with nothing stored', S.getSetting('cardFontPx') === 16 && S.getSetting('theme') === 'system' && S.getSetting('vim') === false);
store.set('literate:cardFontPx', '200');
ok('num clamps to its range', S.getSetting('cardFontPx') === 96);
store.set('literate:theme', 'purple');
ok('str outside its values reads as default', S.getSetting('theme') === 'system');
store.set('literate:printDpi', '450');
ok('num outside its allowed values reads as default', S.getSetting('printDpi') === 300);
S.setSetting('vim', true);
ok('bool writes 1 and reads back', store.get('literate:vim') === '1' && S.getSetting('vim') === true);
store.set('literate:keys', '{not json');
ok('corrupt json reads as default', JSON.stringify(S.getSetting('keys')) === '{}');
S.setSetting('keys', { q: 'tool.move' });
ok('json round-trips', (S.getSetting('keys') as Record<string, string>).q === 'tool.move');
ok('the old literate:* names stay', S.SETTINGS.lens.key === 'literate:lens' && S.SETTINGS.theme.key === 'literate:theme');

const o = S.parsePageSettings('{"lens": "code", "theme": "dark", "vim": true, "cardFontPx": 40}');
ok('a page overrides only rows marked page', JSON.stringify(o) === JSON.stringify({ lens: 'code', theme: 'dark' }), JSON.stringify(o));
S.setPageSettings(o);
store.set('literate:theme', 'light');
ok('an override wins while set, the device value stays stored', S.getSetting('theme') === 'dark' && S.storedSetting('theme') === 'light');
S.setPageSettings({});
ok('clearing the overrides brings the device value back', S.getSetting('theme') === 'light');
// r[verify app.settings.page-no-run] (safety-2026-11-28, S5)
ok('a page cannot open itself in the run lens', JSON.stringify(S.parsePageSettings('{"lens": "run", "theme": "dark"}')) === JSON.stringify({ theme: 'dark' }));
ok('bad page settings are ignored', JSON.stringify(S.parsePageSettings('nope')) === '{}' && JSON.stringify(S.parsePageSettings('{"theme": "purple"}')) === '{}');

// r[verify app.theme.system] r[verify app.theme.choice] r[verify app.theme.live]
// The theme: System by default, read from the OS; Light and Dark are
// stored choices; an OS change reaches a listener.
{
    let dark = false;
    const listeners = new Set<(e: { matches: boolean }) => void>();
    (globalThis as { matchMedia?: unknown }).matchMedia = (q: string) => ({
        get matches() {
            return q === '(prefers-color-scheme: dark)' && dark;
        },
        addEventListener: (_: string, h: (e: { matches: boolean }) => void) => void listeners.add(h),
        removeEventListener: (_: string, h: (e: { matches: boolean }) => void) => void listeners.delete(h),
    });
    const C = await import('../src/app/colorscheme.ts');
    store.delete('literate:theme');
    ok('the theme choice starts as System', S.getSetting('theme') === 'system' && S.SETTINGS.theme.values.join() === 'system,light,dark');
    ok('System on a light OS shows light', C.resolveTheme(S.getSetting('theme')) === 'light');
    dark = true;
    ok('System on a dark OS shows dark', C.systemTheme() === 'dark' && C.resolveTheme(S.getSetting('theme')) === 'dark');
    S.setSetting('theme', 'light');
    ok('Light is stored and beats a dark OS', store.get('literate:theme') === 'light' && C.resolveTheme(S.getSetting('theme')) === 'light');
    S.setSetting('theme', 'dark');
    dark = false;
    ok('Dark is stored and beats a light OS', C.resolveTheme(S.getSetting('theme')) === 'dark');
    store.set('literate:theme', 'light');
    ok('an old saved light choice carries over', S.getSetting('theme') === 'light');
    const seen: string[] = [];
    const off = C.onSystemTheme((t) => seen.push(t));
    for (const h of listeners) h({ matches: true });
    for (const h of listeners) h({ matches: false });
    off();
    ok('an OS change reaches the listener, and unsubscribing stops it', seen.join() === 'dark,light' && listeners.size === 0, seen.join());
    S.setPageSettings(S.parsePageSettings('{"theme": "dark", "lens": "code"}'));
    ok('a page may override the theme', S.getSetting('theme') === 'dark');
    S.dropPageSetting('theme');
    ok("the reader's choice drops the page's theme override, not its lens", S.getSetting('theme') === 'light' && S.getSetting('lens') === 'code');
    S.setPageSettings({});
    delete (globalThis as { matchMedia?: unknown }).matchMedia;
    ok('without matchMedia, System shows light', C.systemTheme() === 'light' && C.onSystemTheme(() => {})() === undefined);
    store.delete('literate:theme');
}

// r[verify app.voice.persist] r[verify app.voice.default]
ok('voice starts as voice activation, automatic, mic at 100%', S.getSetting('voiceMode') === 'vad' && S.getSetting('voiceAuto') === true && S.getSetting('micGain') === 1);
store.set('nina:voice-mode', 'whisper');
ok('an unknown voice mode reads as voice activation', S.getSetting('voiceMode') === 'vad');
S.setSetting('voiceMode', 'ptt');
ok('the old nina:voice-mode key carries a saved choice', store.get('nina:voice-mode') === 'ptt' && S.getSetting('voiceMode') === 'ptt');
store.set('nina:mic-gain', '7');
store.set('nina:voice-threshold', '-200');
ok('mic volume and sensitivity clamp to their ranges', S.getSetting('micGain') === 2 && S.getSetting('voiceThreshold') === -80);
S.setSetting('voiceVolumes', { ana: 1.5, bo: 0 });
ok('person volumes round-trip by name', JSON.stringify(S.getSetting('voiceVolumes')) === '{"ana":1.5,"bo":0}');
ok('a page cannot set voice rows', JSON.stringify(S.parsePageSettings('{"voiceMode": "open", "micGain": 2}')) === '{}');

// the page's own theme is one key of its `settings` meta: setting it keeps
// the other keys, clearing it to "follow the reader" drops only it
const set1 = S.withPageSetting('{"lens":"code"}', 'theme', 'light');
ok('a page theme joins the meta beside other keys', JSON.stringify(JSON.parse(set1)) === '{"lens":"code","theme":"light"}', set1);
ok('the written meta reads back as the override', S.parsePageSettings(set1).theme === 'light');
ok('clearing it keeps the rest', S.withPageSetting(set1, 'theme', null) === '{"lens":"code"}');
ok('clearing the last key leaves no meta', S.withPageSetting('{"theme":"dark"}', 'theme', null) === '');
ok('a broken meta is replaced', S.withPageSetting('nope', 'theme', 'dark') === '{"theme":"dark"}');
ok('unknown keys a newer client wrote survive', JSON.parse(S.withPageSetting('{"future":1}', 'theme', 'dark')).future === 1);

const L = await import('../src/lenses.ts');
const user = L.userLenses([{ id: 'browse', glyph: '☞', name: 'browse', hint: 'browse', slots: ['map'], tools: ['cursor', 'laser'] }, { id: 'code', name: 'dup' }, { id: 'Bad Id' }]);
ok('a user lens parses; a built-in id or a bad id is skipped', user.length === 1 && user[0].id === 'browse', JSON.stringify(user));
ok('a user lens keeps only known tools', JSON.stringify(user[0].tools) === '["cursor"]');
ok('the built-in lenses are data', L.BUILTIN_LENSES.length === 7 && L.LENS_TOOLS.run.size === 0 && L.LENS_SLOTS.everything.has('export'));

console.log(fails ? `\n${fails} failed` : '\nall ok');
process.exit(fails ? 1 : 0);
