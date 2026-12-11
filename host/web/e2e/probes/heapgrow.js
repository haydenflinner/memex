// heapgrow.js: what a running page added to the JS heap between two
// snapshots, and what keeps it.
//
//   const a = await heapSnap(driver);           // ids + counts
//   ... let the page run ...
//   const g = await heapGrow(driver, a, { top: 12, paths: 3 });
//   g.grew  → [[ 'object:Object', 62463, 122412, 2302 KB ], ...]
//   g.paths → { 'object:Object': ['Foo.bar → Array.[12] → object:Object', ...] }
//
// Node ids are stable across snapshots of one heap, so "new" means an
// id the first snapshot did not have. The paths are the shortest
// strong-retainer paths of a few new nodes of each growing kind. A
// snapshot of a 100 MB heap is some hundred MB of JSON: take two per
// run, not more.

async function take(driver) {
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
    return JSON.parse(chunks.join(''));
}

function kindOf(t, name) {
    if (t === 'string' || t === 'concatenated string' || t === 'sliced string') name = '';
    if (t === 'closure') name = name.slice(0, 50);
    if (t === 'array' || t === 'code') name = name.slice(0, 40);
    return `${t}:${name}`;
}

/// The first snapshot: node ids and live counts per kind.
export async function heapSnap(driver) {
    const snap = await take(driver);
    const nf = snap.snapshot.meta.node_fields;
    const NF = nf.length;
    const nTypes = snap.snapshot.meta.node_types[0];
    const iType = nf.indexOf('type'),
        iName = nf.indexOf('name'),
        iId = nf.indexOf('id'),
        iSize = nf.indexOf('self_size');
    const ids = new Set();
    const counts = new Map();
    const { nodes, strings } = snap;
    for (let i = 0; i < nodes.length; i += NF) {
        ids.add(nodes[i + iId]);
        const t = nTypes[nodes[i + iType]];
        if (t === 'hidden' || t === 'synthetic') continue;
        const k = kindOf(t, strings[nodes[i + iName]]);
        const v = counts.get(k) ?? [0, 0];
        v[0]++;
        v[1] += nodes[i + iSize];
        counts.set(k, v);
    }
    return { ids, counts };
}

/// The second snapshot against `first`: the kinds that grew most (by
/// bytes) and retainer paths for a few new nodes of each.
export async function heapGrow(driver, first, { top = 12, paths = 3, depth = 12 } = {}) {
    const snap = await take(driver);
    const meta = snap.snapshot.meta;
    const nf = meta.node_fields,
        ef = meta.edge_fields;
    const NF = nf.length,
        EF = ef.length;
    const nTypes = meta.node_types[0],
        eTypes = meta.edge_types[0];
    const iType = nf.indexOf('type'),
        iName = nf.indexOf('name'),
        iId = nf.indexOf('id'),
        iSize = nf.indexOf('self_size'),
        iEdges = nf.indexOf('edge_count');
    const eType = ef.indexOf('type'),
        eName = ef.indexOf('name_or_index'),
        eTo = ef.indexOf('to_node');
    const { nodes, edges, strings } = snap;
    const count = nodes.length / NF;
    const counts = new Map();
    const fresh = new Map(); // kind → [node index]
    for (let n = 0; n < count; n++) {
        const i = n * NF;
        const t = nTypes[nodes[i + iType]];
        if (t === 'hidden' || t === 'synthetic') continue;
        const k = kindOf(t, strings[nodes[i + iName]]);
        const v = counts.get(k) ?? [0, 0];
        v[0]++;
        v[1] += nodes[i + iSize];
        counts.set(k, v);
        if (!first.ids.has(nodes[i + iId])) {
            const l = fresh.get(k) ?? [];
            l.push(n);
            fresh.set(k, l);
        }
    }
    const grew = [];
    for (const [k, [n, s]] of counts) {
        const [n0, s0] = first.counts.get(k) ?? [0, 0];
        if (n > n0) grew.push([k, n0, n, Math.round((s - s0) / 1024)]);
    }
    grew.sort((a, b) => b[3] - a[3]);
    // reverse strong edges
    const firstEdge = new Uint32Array(count + 1);
    for (let n = 0, e = 0; n < count; n++) {
        firstEdge[n] = e;
        e += nodes[n * NF + iEdges] * EF;
    }
    firstEdge[count] = edges.length;
    const strong = (e) => {
        const et = eTypes[edges[e + eType]];
        return et !== 'weak' && et !== 'shortcut';
    };
    const inStart = new Uint32Array(count + 1);
    for (let e = 0; e < edges.length; e += EF) if (strong(e)) inStart[edges[e + eTo] / NF + 1]++;
    for (let n = 0; n < count; n++) inStart[n + 1] += inStart[n];
    const fill = inStart.slice(0, count);
    const inFrom = new Uint32Array(inStart[count]);
    const inEdge = new Uint32Array(inStart[count]);
    for (let n = 0; n < count; n++)
        for (let e = firstEdge[n]; e < firstEdge[n + 1]; e += EF) {
            if (!strong(e)) continue;
            const to = edges[e + eTo] / NF;
            inFrom[fill[to]] = n;
            inEdge[fill[to]++] = e;
        }
    const edgeName = (e) => {
        const et = eTypes[edges[e + eType]];
        return et === 'element' || et === 'hidden' ? `[${edges[e + eName]}]` : String(strings[edges[e + eName]]).slice(0, 30);
    };
    const label = (n) => strings[nodes[n * NF + iName]].slice(0, 40);
    const pathOf = (start) => {
        const prev = new Map([[start, null]]);
        const q = [start];
        let end = null;
        for (let h = 0; h < q.length && end === null; h++) {
            const n = q[h];
            for (let k = inStart[n]; k < inStart[n + 1]; k++) {
                const r = inFrom[k];
                if (prev.has(r)) continue;
                prev.set(r, [n, inEdge[k]]);
                if (nTypes[nodes[r * NF + iType]] === 'synthetic') {
                    end = r;
                    break;
                }
                q.push(r);
            }
        }
        const chain = [];
        for (let n = end; n !== null && n !== undefined && n !== start; ) {
            const [child, e] = prev.get(n);
            chain.push(`${label(n)}.${edgeName(e)}`);
            n = child;
        }
        return chain.slice(-depth).join(' → ');
    };
    const out = {};
    for (const [k] of grew.slice(0, top)) {
        const l = fresh.get(k) ?? [];
        if (!l.length) continue;
        // spread the sample over the new nodes
        const pick = [];
        for (let j = 0; j < paths; j++) pick.push(l[Math.floor(((j + 0.5) * l.length) / paths)]);
        out[k] = pick.map(pathOf);
    }
    return { grew, paths: out };
}
