// heapcount.js: count live objects by constructor name in a CDP heap
// snapshot, and name what retains a few of them.
//
//   const r = await heapCensus(driver, ['Doc', 'PageHandle', 'EditorView'], { paths: 2 });
//   r.counts  → { Doc: 3, PageHandle: 40, ..., 'Detached <canvas>': 2 }
//   r.paths   → { Doc: ['Doc ← prev in Context ← ...', ...] }
//
// A snapshot of a 150 MB heap is a few hundred MB of JSON. Call it once
// at the end of a run, not per visit.
export async function heapCensus(driver, names, { paths = 2, depth = 8, skip = null } = {}) {
    const chunks = [];
    const onMsg = (ev) => {
        const m = JSON.parse(ev.data);
        if (m.method === 'HeapProfiler.addHeapSnapshotChunk') chunks.push(m.params.chunk);
    };
    driver.ws.addEventListener('message', onMsg);
    await driver.send('HeapProfiler.enable');
    await driver.send('HeapProfiler.collectGarbage');
    await driver.send('HeapProfiler.takeHeapSnapshot', { reportProgress: false, captureNumericValue: false }, { timeout: 300000 });
    driver.ws.removeEventListener('message', onMsg);
    const snap = JSON.parse(chunks.join(''));
    chunks.length = 0;
    const meta = snap.snapshot.meta;
    const nf = meta.node_fields, ef = meta.edge_fields;
    const NF = nf.length, EF = ef.length;
    const nTypes = meta.node_types[0], eTypes = meta.edge_types[0];
    const iType = nf.indexOf('type'), iName = nf.indexOf('name'), iEdges = nf.indexOf('edge_count');
    // Chrome marks DOM wrappers attached (1) or detached (2) here.
    const iDet = nf.indexOf('detachedness');
    const eType = ef.indexOf('type'), eName = ef.indexOf('name_or_index'), eTo = ef.indexOf('to_node');
    const { nodes, edges, strings } = snap;
    const count = nodes.length / NF;
    const firstEdge = new Uint32Array(count + 1);
    for (let i = 0, e = 0; i < count; i++) {
        firstEdge[i] = e;
        e += nodes[i * NF + iEdges] * EF;
    }
    firstEdge[count] = edges.length;
    const want = new Set(names);
    const counts = {};
    const natives = new Map(); // DOM class → [count, detached]
    const hits = new Map(names.map((n) => [n, []]));
    for (let i = 0; i < count; i++) {
        const t = nTypes[nodes[i * NF + iType]];
        const name = strings[nodes[i * NF + iName]];
        if (t === 'object' && want.has(name)) {
            counts[name] = (counts[name] ?? 0) + 1;
            hits.get(name).push(i);
        }
        if (t === 'native' && /^(Detached )?(HTML|SVG|Text|Comment|Document|CSSStyle)/.test(name)) {
            const k = name.replace(/^Detached /, '').split(/[ <]/)[0];
            const v = natives.get(k) ?? [0, 0];
            v[0]++;
            if (iDet >= 0 && nodes[i * NF + iDet] === 2) v[1]++;
            natives.set(k, v);
            if (want.has(k) && v[0] % 997 === 1) hits.get(k).push(i);
        }
        if ((iDet >= 0 && nodes[i * NF + iDet] === 2 && t === 'native') || (t === 'native' && name.startsWith('Detached '))) {
            counts.Detached = (counts.Detached ?? 0) + 1;
            // every 97th, so the sample spreads over the detached trees
            if (want.has('Detached') && counts.Detached % 97 === 1) hits.get('Detached').push(i);
        }
    }
    const out = { counts, paths: {}, dom: Object.fromEntries([...natives].sort((a, b) => b[1][0] - a[1][0]).slice(0, 12)) };
    if (!paths) return out;
    // Reverse edges for the retainer walk (weak edges skipped), as
    // typed arrays: in-degree prefix sums, then the edge slots.
    const strong = (e) => {
        const et = eTypes[edges[e + eType]];
        return et !== 'weak' && et !== 'shortcut';
    };
    const inStart = new Uint32Array(count + 1);
    for (let e = 0; e < edges.length; e += EF) if (strong(e)) inStart[edges[e + eTo] / NF + 1]++;
    for (let i = 0; i < count; i++) inStart[i + 1] += inStart[i];
    const fill = inStart.slice(0, count);
    const inFrom = new Uint32Array(inStart[count]);
    const inEdge = new Uint32Array(inStart[count]);
    for (let i = 0; i < count; i++)
        for (let e = firstEdge[i]; e < firstEdge[i + 1]; e += EF) {
            if (!strong(e)) continue;
            const to = edges[e + eTo] / NF;
            inFrom[fill[to]] = i;
            inEdge[fill[to]++] = e;
        }
    const edgeName = (e) => {
        const et = eTypes[edges[e + eType]];
        return et === 'element' || et === 'hidden' ? `[${edges[e + eName]}]` : String(strings[edges[e + eName]]);
    };
    const retainersOf = function* (n) {
        for (let k = inStart[n]; k < inStart[n + 1]; k++) yield [inFrom[k], edgeName(inEdge[k])];
    };
    const label = (i) => `${strings[nodes[i * NF + iName]].slice(0, 40)}`;
    for (const [name, list] of hits) {
        out.paths[name] = list.slice(0, paths).map((start) => {
            // BFS to a GC root-ish node (synthetic), shortest retainer path.
            const prev = new Map([[start, null]]);
            const q = [start];
            let end = null;
            while (q.length && end === null) {
                const n = q.shift();
                for (const [r, edge] of retainersOf(n)) {
                    if (prev.has(r)) continue;
                    if (skip && skip.test(strings[nodes[r * NF + iName]])) continue;
                    prev.set(r, [n, edge]);
                    if (nTypes[nodes[r * NF + iType]] === 'synthetic') {
                        end = r;
                        break;
                    }
                    q.push(r);
                }
            }
            const chain = [];
            for (let n = end; n !== null && n !== undefined && n !== start; ) {
                const [child, edge] = prev.get(n);
                chain.push(`${label(n)}.${edge}`);
                n = child;
            }
            // A detached subtree's parent links say nothing; fold them.
            const fold = [];
            for (const c of chain) {
                if (/^(Detached )?HTML\w*Element|^Detached /.test(c) && fold.length && /^(Detached )?HTML\w*Element|^Detached /.test(fold[fold.length - 1])) fold[fold.length - 1] = 'Detached …';
                else fold.push(c);
            }
            return fold.slice(-depth).join(' → ') + ` → ${name}`;
        });
    }
    return out;
}
