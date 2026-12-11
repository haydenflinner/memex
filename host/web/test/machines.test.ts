// node test/machines.test.ts. Verifies the Nina-native machine
// replication book, Mimas kit validation, NixOS/Disko/script emitters,
// CLI ejection, shell syntax and dry-run replication commands.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, realpathSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { parseChapter } from '../src/chapter.ts';
import { assembleSource } from '../src/assemble.ts';
import { homeName, indexName, shelfOf } from '../src/shelves.ts';
import { usesLiveEnv, withEnv } from '../src/liveenv.ts';
import { litResolver, ownSource, web } from '../scripts/pagesrc.ts';

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? '✅' : '❌'} ${name}${ok || !detail ? '' : `. ${detail}`}`);
    if (!ok) failed++;
};

// ---------------------------------------------------------- shelf wiring

check('machines book lives on the work shelf', shelfOf('machines') === 'work');
check('machines index resolves under work/machines', indexName('machines') === 'work/machines');
check('fleet page resolves under machines/fleet', homeName('machines', 'fleet') === 'machines/fleet');

// ---------------------------------------------------------- Mimas checks

await init({
    module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')),
});

function runLitChecks(relPath: string) {
    const abs = join(web, relPath);
    const raw = readFileSync(abs, 'utf8');
    const cells = relPath.endsWith('.lina')
        ? [{ kind: 'code' as const, text: raw }]
        : parseChapter(raw);
    const { src, missing } = assembleSource(cells, ownSource(cells), litResolver([dirname(abs)]));
    const rep = JSON.parse(new PageHandle().runChecksSource(src));
    return { missing, rep };
}

const kitRes = runLitChecks('lessons/fleet-kit.lina');
check('fleet-kit.lina has no missing imports', kitRes.missing.length === 0, kitRes.missing.join(', '));
check('fleet-kit.lina compiles cleanly', !kitRes.rep.compileError, String(kitRes.rep.compileError ?? ''));
const kitChecks = kitRes.rep.results ?? [];
check('fleet-kit.lina runs checks and all pass', kitChecks.length > 0 && kitChecks.every((c: { ok: boolean }) => c.ok), JSON.stringify(kitChecks.filter((c: { ok: boolean }) => !c.ok)));

const fleetRes = runLitChecks('lessons/machines/fleet.memex');
check('machines/fleet.memex has no missing imports', fleetRes.missing.length === 0, fleetRes.missing.join(', '));
check('machines/fleet.memex compiles cleanly', !fleetRes.rep.compileError, String(fleetRes.rep.compileError ?? ''));
const fleetChecks = fleetRes.rep.results ?? [];
check('machines/fleet.memex runs checks and all pass', fleetChecks.length > 0 && fleetChecks.every((c: { ok: boolean }) => c.ok), JSON.stringify(fleetChecks.filter((c: { ok: boolean }) => !c.ok)));

// ---------------------------------------------------------- Typst prose typeset

{
    const abs = join(web, 'lessons/machines/fleet.memex');
    const cells = parseChapter(readFileSync(abs, 'utf8'));
    const { src } = assembleSource(cells, ownSource(cells), litResolver([dirname(abs)]));
    const page = new PageHandle();
    const env = JSON.parse(page.liveDrawsSource(src, undefined, undefined, true)).env;
    let proseErrors = 0;
    let liveEnvCount = 0;
    for (const c of cells) {
        if (c.kind !== 'prose') continue;
        let markup = c.text;
        if (usesLiveEnv(markup)) {
            liveEnvCount++;
            markup = withEnv(markup, env);
        }
        const bake = JSON.parse(page.typesetMarkup(markup, 560));
        if (bake.error) proseErrors++;
    }
    check('all prose cards typeset with zero Typst errors (including live #m. holes)', proseErrors === 0 && liveEnvCount > 0, `errors=${proseErrors} liveEnv=${liveEnvCount}`);
}

// ---------------------------------------------------------- Negative validation (secrets guard)

{
    const abs = join(web, 'lessons/machines/fleet.memex');
    const tampered = readFileSync(abs, 'utf8').replace(
        'Welcome to Nina. Save long-term work in Nina pages or Git.',
        '-----BEGIN OPENSSH PRIVATE KEY-----',
    );
    const cells = parseChapter(tampered);
    const { src } = assembleSource(cells, ownSource(cells), litResolver([dirname(abs)]));
    const rep = JSON.parse(new PageHandle().runChecksSource(src));
    const planValidCheck = (rep.results ?? []).find((c: { name: string }) => c.name === 'plan_valid');
    check('secrets-boundary guard rejects OPENSSH private key in home_seed', !!planValidCheck && planValidCheck.ok === false);
}

// ---------------------------------------------------------- CLI ejector + dry-run

// The real path: on macOS tmpdir() is /var/..., a link to /private/var/..., and the script prints the target.
const outDir = realpathSync(mkdtempSync(join(tmpdir(), 'nina-machines-test-')));
try {
    const ejectOut = execFileSync(
        process.execPath,
        [join(web, 'scripts/machine-eject.mjs'), '--out', outDir],
        { cwd: web, encoding: 'utf8' },
    );
    check('machine-eject.mjs succeeds', ejectOut.includes('Ejected nina-studio'), ejectOut);

    const flakePath = join(outDir, 'flake.nix');
    const diskoPath = join(outDir, 'disko-layout.nix');
    const scriptPath = join(outDir, 'replicate.sh');
    const manifestPath = join(outDir, 'fleet-manifest.json');
    check(
        'all four bundle files exist',
        existsSync(flakePath) && existsSync(diskoPath) && existsSync(scriptPath) && existsSync(manifestPath),
    );

    const flake = readFileSync(flakePath, 'utf8');
    const disko = readFileSync(diskoPath, 'utf8');
    const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'));

    check('flake.nix configures Harmonia cache on controller', flake.includes('services.harmonia = lib.mkIf') && flake.includes('controllerIp = "10.0.0.99"') && flake.includes('cachePort = 5000'));
    check('flake.nix configures EFI bootloader, client SSH firewall restriction, and credential files', flake.includes('boot.loader.systemd-boot.enable = true;') && flake.includes('openFirewall = isController;') && flake.includes('hashedPasswordFile =') && flake.includes('services.openssh.authorizedKeysFiles'));
    check('flake.nix configures Nina desktop launcher and valid Nix favorite-apps list', flake.includes('makeDesktopItem') && flake.includes('nina.desktop') && flake.includes('favorite-apps = [ "nina.desktop"'));
    check('flake.nix configures root-owned seed and clean-boot home reset with Nix snapshotKeep', flake.includes('chown -R root:root /var/lib/nina-home-seed') && flake.includes('${toString snapshotKeep} + 1'));
    check('disko-layout.nix defines @root, @home-${userAccount}, @snapshots', disko.includes('@root') && disko.includes('@home-${userAccount}') && disko.includes('@snapshots'));
    check('manifest lists 4 hosts with controller at 10.0.0.99', manifest.valid === true && manifest.hosts.length === 4 && manifest.controllerIp === '10.0.0.99');

    // Shell syntax check
    execFileSync('bash', ['-n', scriptPath], { encoding: 'utf8' });
    check('replicate.sh passes bash -n', true);

    // Dry-run status, update, and install
    const statusOut = execFileSync('bash', [scriptPath, '--dry-run', 'status'], { encoding: 'utf8' });
    check('replicate.sh --dry-run status probes controller and clients', statusOut.includes('probe controller') && statusOut.includes('10.0.0.99') && statusOut.includes('probe pc01') && statusOut.includes('10.0.0.1'), statusOut);

    const updateOut = execFileSync('bash', [scriptPath, '--dry-run', 'update', 'all'], { encoding: 'utf8' });
    check('replicate.sh --dry-run update all plans nixos-rebuild for clients', updateOut.includes(`nixos-rebuild switch --flake ${outDir}#pc01 --target-host root@10.0.0.1`) && updateOut.includes('--target-host root@10.0.0.3'), updateOut);

    const installOut = execFileSync('bash', [scriptPath, '--dry-run', 'install', 'pc01'], { encoding: 'utf8' });
    check('replicate.sh --dry-run install pc01 plans nixos-anywhere', installOut.includes('WARNING: Fresh install of pc01 (10.0.0.1) will ERASE /dev/nvme0n1') && installOut.includes(`nixos-anywhere -- --flake ${outDir}#pc01 root@10.0.0.1`), installOut);
} finally {
    rmSync(outDir, { recursive: true, force: true });
}

if (failed) {
    console.error(`\n${failed} check(s) failed`);
    process.exit(1);
}
console.log('\nAll machine replication checks passed.');
