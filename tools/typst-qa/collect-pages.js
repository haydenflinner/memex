// Every prose card the shipped pages hold (bundleSpecs), built in the app
// with a doc that only records addCard. An /eval body for e2e/live.js:
//   cd host/web && node e2e/live.js --port 7411 &
//   curl -s -m 280 localhost:7411/eval --data-binary @../../tools/typst-qa/collect-pages.js \
//     | python3 -c 'import json,sys; [print(json.dumps(r)) for r in json.load(sys.stdin)["value"]["out"]]' > /tmp/pages.jsonl
return await (async () => {
    const b = await __lit.mod('bundle');
    const out = [];
    const fails = [];
    for (const s of b.bundleSpecs()) {
        if (b.isBaked(s)) continue;
        let i = 0;
        const rec = new Proxy(function () {}, {
            get: (_t, k) =>
                k === 'addCard'
                    ? (x, y, w, kind, text) => {
                          if (kind === 'prose' && typeof text === 'string' && text.trim())
                              out.push({ id: `page:${s.name}#${i}`, markup: text, w: Math.max(200, Number(w) || 660) });
                          i++;
                          return `c${i}`;
                      }
                    : k === Symbol.toPrimitive
                      ? () => 0
                      : k === 'then'
                        ? undefined
                        : rec,
            apply: () => rec,
        });
        try {
            await s.build(rec, rec);
        } catch (e) {
            fails.push(`${s.name}: ${String((e && e.message) || e).slice(0, 100)}`);
        }
    }
    return { n: out.length, fails, out };
})();
