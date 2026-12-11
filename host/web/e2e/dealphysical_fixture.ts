import { execFileSync } from 'node:child_process';
import { copyFileSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { PNG } from 'pngjs';

export function makeDealCameraFixture(dir: string) {
    const games = new URL('../games/', import.meta.url).pathname;
    copyFileSync(join(games, 'deal-cards.csv'), join(dir, 'deal-cards.csv'));
    for (const name of ['deal-print', 'deal-zones-print']) {
        copyFileSync(join(games, `${name}.typ`), join(dir, `${name}.typ`));
        execFileSync('typst', ['compile', '--root', dir, join(dir, `${name}.typ`), join(dir, `${name}.pdf`)]);
        execFileSync('pdftoppm', ['-f', '1', '-singlefile', '-r', '100', '-png', join(dir, `${name}.pdf`), join(dir, name)]);
    }
    const mat = PNG.sync.read(readFileSync(join(dir, 'deal-zones-print.png')));
    const sheet = PNG.sync.read(readFileSync(join(dir, 'deal-print.png')));
    const x0 = 40, y0 = 40, cw = 250, ch = 350;
    const paste = (dx: number, dy: number) => {
        for (let y = 0; y < ch; y++) for (let x = 0; x < cw; x++) {
            const src = ((y0 + y) * sheet.width + x0 + x) * 4;
            const dst = ((dy + y) * mat.width + dx + x) * 4;
            for (let c = 0; c < 4; c++) mat.data[dst + c] = sheet.data[src + c];
        }
    };
    paste(Math.round((.45 + 3.65 / 2 - 1.25) * 100), Math.round((7.15 + 3.05 / 2 - 1.75) * 100));
    const png = join(dir, 'table.png');
    writeFileSync(png, PNG.sync.write(mat));
    const path = join(dir, 'deal.y4m');
    execFileSync('ffmpeg', ['-v', 'error', '-loop', '1', '-i', png, '-t', '3', '-r', '5', '-vf', 'scale=-2:700,pad=1280:720:(ow-iw)/2:(oh-ih)/2:color=gray', '-pix_fmt', 'yuv420p', '-f', 'yuv4mpegpipe', path]);
    return { path, png };
}
