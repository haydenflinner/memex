// node --test test/coverage_flows_enumdrop.test.ts
// Coverage for the inline enum picker (`nina/enumdrop.lina`): enum
// declarations with comments, payloads and generics; tokens inside
// strings and comments; the portal round trip; and the dropdown menu,
// driven over a small fake DOM (keyboard, outside press, pick). The
// flows e2e suites drive the real menu in the browser.
import test from 'node:test';
import assert from 'node:assert/strict';
import {
    BUILTIN_ENUM_DEFS,
    extractEnumDefs,
    findEnumTokens,
    enumTokenAt,
    replaceEnumVariant,
    enumPortalRoundTrip,
    openEnumDropdownAt,
    closeEnumDropdown,
    enumDropExt,
} from '../src/enumdrop.gen.ts';

test('enum bodies skip comments, payloads, generics and duplicates', () => {
    const src = [
        'enum Shape {',
        '    // a line comment, Fake,',
        '    Circle(r: float, Tag<A, B>),',
        '    /* a block, Ghost, */ Square { side: float },',
        '    Tri<T>,',
        '    Circle,',
        '}',
    ].join('\n');
    const defs = extractEnumDefs([src], false);
    assert.deepEqual(defs.get('Shape'), ['Circle', 'Square', 'Tri']);
});

test('only real enum declarations count', () => {
    const defs = extractEnumDefs(
        [
            '// enum Commented { A, B }',
            'let s = "enum InString { A, B }"; let esc = "a \\" enum Esc { A, B }"',
            'enum lower { A, B }',
            'enum One { Only }',
            'enumerate Thing { A, B }',
            'enum Semi; enum Open { A, B',
            'fn f() { let enum_like = 1; }',
            'enum Good { Yes, No }',
        ],
        false,
    );
    assert.deepEqual([...defs.keys()], ['Good']);
    assert.equal(extractEnumDefs([''], false).size, 0, 'an empty source adds nothing');
});

test('builtins are included unless asked not to', () => {
    const on = extractEnumDefs([]);
    for (const d of BUILTIN_ENUM_DEFS) assert.deepEqual(on.get(d.name), d.variants);
    assert.equal(extractEnumDefs([], false).size, 0);
});

test('tokens are found outside strings and comments, for known variants only', () => {
    const defs = extractEnumDefs(['enum Cam { Pres, World3D }']);
    const src = 'let a = Cam::Pres; // Cam::World3D\nlet s = "Cam::Pres \\" Cam::World3D"\nlet b = Cam::Nope; let c = xCam::Pres; let d = Other::Pres; let e = Cam::\nlet f = Cam::World3D';
    const hits = findEnumTokens(src, defs);
    assert.deepEqual(hits.map((h) => src.slice(h.from, h.to)), ['Cam::Pres', 'Cam::World3D']);
    assert.deepEqual(hits[0].variants, ['Pres', 'World3D']);
    assert.equal(enumTokenAt(src, src.indexOf('Cam::Pres') + 3, defs)?.variant, 'Pres');
    assert.equal(enumTokenAt(src, 2, defs), null);
});

test('a variant swap rewrites only the token, and only to a real variant', () => {
    const defs = extractEnumDefs([]);
    const src = 'let cam = CamMode::Pres;';
    const hit = enumTokenAt(src, src.indexOf('Pres'), defs)!;
    assert.equal(replaceEnumVariant(src, hit, 'World3D'), 'let cam = CamMode::World3D;');
    assert.equal(replaceEnumVariant(src, hit, 'Bogus'), src);
    assert.equal(replaceEnumVariant(src, hit, ''), src);
});

test('the portal round trip uses the page sources for the enum', () => {
    const portal = 'let v = Mood::Calm;';
    const r = enumPortalRoundTrip(portal, ['enum Mood { Calm, Loud }'], portal.indexOf('Calm'), 'Loud');
    assert.equal(r.changed, true);
    assert.equal(r.nextSrc, 'let v = Mood::Loud;');
    const miss = enumPortalRoundTrip(portal, [], portal.indexOf('Calm'), 'Loud');
    assert.deepEqual(miss, { hit: null, nextSrc: portal, changed: false });
    const same = enumPortalRoundTrip(portal, ['enum Mood { Calm, Loud }'], portal.indexOf('Calm'), 'Calm');
    assert.equal(same.changed, false);
});

// ---------------------------------------------------------------------
// A fake DOM, just enough for the dropdown.
type Listener = (ev: Record<string, unknown>) => void;
class FakeEl {
    tag: string;
    className = '';
    textContent = '';
    attrs: Record<string, string> = {};
    children: FakeEl[] = [];
    parent: FakeEl | null = null;
    style: Record<string, string> = {};
    listeners: Record<string, Listener[]> = {};
    focused = false;
    constructor(tag: string) {
        this.tag = tag;
    }
    setAttribute(k: string, v: string) {
        this.attrs[k] = v;
    }
    appendChild(c: FakeEl) {
        c.parent = this;
        this.children.push(c);
        return c;
    }
    append(...cs: FakeEl[]) {
        for (const c of cs) this.appendChild(c);
    }
    remove() {
        if (this.parent) this.parent.children = this.parent.children.filter((c) => c !== this);
        this.parent = null;
    }
    contains(n: FakeEl | null): boolean {
        for (let p = n; p; p = p.parent) if (p === this) return true;
        return false;
    }
    addEventListener(t: string, f: Listener) {
        (this.listeners[t] ??= []).push(f);
    }
    getBoundingClientRect() {
        return { width: 160, height: 120, left: 0, top: 0, right: 160, bottom: 120 };
    }
    focus() {
        this.focused = true;
    }
}
function fakeDocument() {
    const body = new FakeEl('body');
    const docListeners: Record<string, Listener[]> = {};
    return {
        body,
        docListeners,
        createElement: (t: string) => new FakeEl(t),
        addEventListener: (t: string, f: Listener) => (docListeners[t] ??= []).push(f),
        removeEventListener: (t: string, f: Listener) => {
            docListeners[t] = (docListeners[t] ?? []).filter((x) => x !== f);
        },
        fire(t: string, ev: Record<string, unknown>) {
            for (const f of [...(docListeners[t] ?? [])]) f(ev);
        },
    };
}
const ev = (extra: Record<string, unknown> = {}) => {
    const e = { prevented: false, stopped: false, preventDefault() { e.prevented = true; }, stopPropagation() { e.stopped = true; }, ...extra };
    return e;
};

test('without a document the dropdown is a no-op', () => {
    const hit = enumTokenAt('CamMode::Pres', 0, extractEnumDefs([]))!;
    const close = openEnumDropdownAt(10, 10, hit, () => assert.fail('no pick without a menu'));
    assert.equal(typeof close, 'function');
    close();
    closeEnumDropdown();
});

test('the dropdown lists every variant, marks the current one and picks on click', () => {
    const doc = fakeDocument();
    const g = globalThis as Record<string, unknown>;
    g.document = doc;
    g.innerWidth = 300;
    g.innerHeight = 200;
    try {
        const hit = enumTokenAt('CamMode::World3D', 3, extractEnumDefs([]))!;
        const picked: string[] = [];
        openEnumDropdownAt(290, 190, hit, (v) => picked.push(v));
        const menu = doc.body.children[0];
        assert.equal(menu.className, 'cm-enumdrop');
        assert.equal(menu.attrs['aria-label'], 'Select CamMode variant');
        const items = menu.children.filter((c) => c.tag === 'button');
        assert.deepEqual(items.map((b) => b.children[0].textContent), ['CamMode::Pres', 'CamMode::World3D', 'CamMode::Overview']);
        assert.equal(items[1].className, 'cm-enumdrop-item active');
        assert.equal(items[1].attrs['aria-checked'], 'true');
        assert.equal(items[1].focused, true, 'the current variant has focus');
        // kept inside the window: 300 - 160 - 8, 200 - 120 - 8
        assert.deepEqual([menu.style.left, menu.style.top], ['132px', '72px']);
        // arrows move focus round the list
        doc.fire('keydown', ev({ key: 'ArrowDown' }));
        assert.equal(items[2].focused, true);
        doc.fire('keydown', ev({ key: 'ArrowDown' }));
        assert.equal(items[0].focused, true);
        doc.fire('keydown', ev({ key: 'ArrowUp' }));
        doc.fire('keydown', ev({ key: 'x' }));
        // a press inside the menu keeps it open
        doc.fire('pointerdown', ev({ target: items[0] }));
        assert.equal(doc.body.children.length, 1);
        // a click picks and closes
        const click = ev();
        items[0].listeners.click[0](click);
        assert.deepEqual(picked, ['Pres']);
        assert.equal(click.prevented, true);
        assert.equal(doc.body.children.length, 0);
        assert.equal((doc.docListeners.keydown ?? []).length, 0, 'listeners are removed');
    } finally {
        delete g.document;
    }
});

test('Escape, an outside press, or a second menu closes the first', () => {
    const doc = fakeDocument();
    const g = globalThis as Record<string, unknown>;
    g.document = doc;
    try {
        const hit = enumTokenAt('Theme::Dark', 0, extractEnumDefs([]))!;
        const close = openEnumDropdownAt(5, 5, hit, () => {});
        const esc = ev({ key: 'Escape' });
        doc.fire('keydown', esc);
        assert.equal(esc.prevented && esc.stopped, true);
        assert.equal(doc.body.children.length, 0);
        close(); // closing twice is safe
        openEnumDropdownAt(5, 5, hit, () => {});
        doc.fire('pointerdown', ev({ target: null }));
        assert.equal(doc.body.children.length, 0, 'an outside press closes it');
        openEnumDropdownAt(5, 5, hit, () => {});
        openEnumDropdownAt(5, 5, hit, () => {});
        assert.equal(doc.body.children.length, 1, 'a new menu replaces the open one');
        closeEnumDropdown();
        assert.equal(doc.body.children.length, 0);
    } finally {
        delete g.document;
    }
});

test('the editor extension builds without a view', () => {
    const ext = enumDropExt(() => ['enum Cam { A, B }'], () => {});
    assert.equal(Array.isArray(ext) && ext.length, 2);
});
