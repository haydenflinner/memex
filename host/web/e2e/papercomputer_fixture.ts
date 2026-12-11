// A fake camera for the paper computer: the real print sheet (Typst
// pixels of `games/papercomputer-print.typ`, sheet 1) lies on a grey
// table, and a finger-coloured shape covers tag 60 for a second and a
// half of every seven. Chrome plays the film in a loop as its camera.
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { PNG } from 'pngjs';

/// The tags on sheet 1: four corners, four pads, eight commands.
export const SHEET1_IDS = [40, 41, 42, 43, 60, 61, 62, 63, 100, 101, 102, 103, 104, 105, 106, 107];
/// The film: seconds of rest, of cover, of rest again.
export const FILM = { rest: 3, cover: 1.5, tail: 2.5, fps: 10 };

export function makePaperFixture(dir: string) {
    const typ = new URL('../games/papercomputer-print.typ', import.meta.url).pathname;
    const sheet = join(dir, 'sheet.png');
    // 100 px an inch: the letter sheet is 850 x 1100 px
    execFileSync('typst', ['compile', '--pages', '1', '--ppi', '100', typ, sheet]);
    const png = PNG.sync.read(readFileSync(sheet));
    const mm = (v: number) => Math.round((v * 100) / 25.4);
    // tag 60's black square is at (36.5 mm, 84 mm), 25 mm a side. A finger
    // comes from below and covers it and the white around it.
    const [x0, x1, y0, y1] = [mm(34), mm(64), mm(81), mm(136)];
    for (let y = y0; y < y1; y++)
        for (let x = x0; x < x1; x++) {
            // round the fingertip
            const cx = (x0 + x1) / 2,
                r = (x1 - x0) / 2;
            if (y < y0 + r && Math.hypot(x - cx, y - (y0 + r)) > r) continue;
            const i = (y * png.width + x) * 4;
            png.data[i] = 224;
            png.data[i + 1] = 172;
            png.data[i + 2] = 135;
            png.data[i + 3] = 255;
        }
    const covered = join(dir, 'covered.png');
    writeFileSync(covered, PNG.sync.write(png));
    const path = join(dir, 'paper.y4m');
    const still = (file: string, secs: number) => ['-loop', '1', '-t', String(secs), '-i', file];
    execFileSync('ffmpeg', [
        '-v', 'error',
        ...still(sheet, FILM.rest), ...still(covered, FILM.cover), ...still(sheet, FILM.tail),
        '-filter_complex', '[0:v][1:v][2:v]concat=n=3:v=1:a=0,scale=-2:700,pad=1280:720:(ow-iw)/2:(oh-ih)/2:color=gray,format=yuv420p',
        '-r', String(FILM.fps), '-f', 'yuv4mpegpipe', path,
    ]);
    return { path, sheet, covered };
}
