// Thin JS wrapper over NAPA's C core compiled to wasm (emcc -O2 -DNAPA_NO_SIMD).
// detect(gray Uint8Array, w, h) -> [{id, hamming, margin, corners:[[x,y]x4]}], pixel-centre coords.
import createNapa from './napa.mjs';
export async function napa({ minTagPx = 22, maxHamming = 3 } = {}) {
  const M = await createNapa();
  const det = M._napa_create();
  const P = M._malloc(24), MAX = 64, OUT = M._malloc(80 * MAX);
  let imgPtr = 0, imgLen = 0;
  const setParams = () => { const i = P >> 2; M.HEAP32.set([minTagPx, maxHamming, 20, 22, 25, 2], i); };
  setParams();
  return {
    detect(gray, w, h) {
      if (gray.length > imgLen) { if (imgPtr) M._free(imgPtr); imgPtr = M._malloc(gray.length); imgLen = gray.length; }
      M.HEAPU8.set(gray, imgPtr);
      const n = M._napa_detect(det, imgPtr, w, h, w, P, OUT, MAX);
      if (n < 0) throw new Error('napa_detect ' + n);
      const out = [];
      for (let k = 0; k < n; k++) {
        const b = OUT + 80 * k;
        const c = M.HEAPF64.subarray((b + 16) >> 3, (b + 16 + 64) >> 3);
        out.push({ id: M.HEAP32[b >> 2], hamming: M.HEAP32[(b + 4) >> 2], margin: M.HEAPF32[(b + 8) >> 2],
                   corners: [[c[0], c[1]], [c[2], c[3]], [c[4], c[5]], [c[6], c[7]]] });
      }
      return out;
    },
  };
}
