// The PDF standards every print output compiles to. `ua-1` (PDF/UA-1)
// is the accessibility standard: typst writes a tagged structure tree
// and fails the build on a figure without alt text or a document
// without a title. `a-2b` (PDF/A-2b) adds the archival profile.
// `--pdf-standard` is a compile flag, so it lives here, not in
// print.typ. Verified on typst 0.15.1; ua-1 needs a recent typst.
import { execFileSync } from 'node:child_process';

export const PDF_STANDARD = 'ua-1,a-2b';

/// `typst compile <typPath> <pdfPath>` with the print standard enforced.
export function compilePdf(typPath: string, pdfPath: string) {
    execFileSync('typst', ['compile', '--pdf-standard', PDF_STANDARD, typPath, pdfPath], { stdio: 'inherit' });
}
