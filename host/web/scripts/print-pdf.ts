// The PDF standards every print output compiles to. `ua-1` (PDF/UA-1)
// is the accessibility standard: typst writes a tagged structure tree
// and fails the build on a figure without alt text or a document
// without a title. `a-2b` (PDF/A-2b) adds the archival profile.
// `--pdf-standard` is a compile flag, so it lives here, not in
// print.typ. Verified on typst 0.15.1; ua-1 needs a recent typst.
import { execFileSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { dirname, join } from 'node:path';

export const PDF_STANDARD = 'ua-1,a-2b';

const TYPST_PACKAGES_DIR = join(dirname(new URL(import.meta.url).pathname), '..', 'public', 'typst-packages');

/// `typst compile <typPath> <pdfPath>` with the print standard and offline
/// runtime Typst package store enforced.
// r[impl app.prose.packages]
export function compilePdf(typPath: string, pdfPath: string) {
    const pkgArgs = existsSync(TYPST_PACKAGES_DIR) ? ['--package-path', TYPST_PACKAGES_DIR] : [];
    execFileSync('typst', ['compile', ...pkgArgs, '--pdf-standard', PDF_STANDARD, typPath, pdfPath], { stdio: 'inherit' });
}
