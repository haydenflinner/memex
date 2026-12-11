// Short 03 wide — the landscape cut of 🎬/music-of-the-primes/demo
// (contract 428f5b13): one shoot's worth of story, a 1920x1080 frame.
// The beats are shared with the portrait short — same pages, same
// moves, same words; only the frame and the camera margin change.

export const meta = {
    id: 's03-primes-demo-wide',
    number: 'Short',
    title: 'Do the primes hide music?',
    subtitle: 'a live page, played',
    voice: 'am_michael',
    page: '@moose/prime-piano',
    size: [1920, 1080],
    titleSeconds: 1.6,
    endSeconds: 2.4,
};

import { beats as shared } from '../s03-primes-demo/beats.mjs';

// The landscape demo runs 60–90 s where the portrait short runs under
// 60, so the wide cut carries one more composed beat: the numbers the
// film showed, named as real — the contract's trace, inside the film.
const numbers = {
    id: 'numbers',
    label: 'every number is real',
    card: {
        kind: 'list',
        items: [
            '2·3·5·7·11 = 2310 — the echo beside the line, live',
            'γ₁ = 14.134725 — the first zero on the critical line',
            'ψ(x) — the staircase, counting the primes',
        ],
    },
    vo: 'Every number in this film came off the live page — the echo, the first zero, the staircase itself. None of it was staged.',
};

export const beats = [...shared.slice(0, -1), numbers, shared[shared.length - 1]];
