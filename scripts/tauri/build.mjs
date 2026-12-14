import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { chmod, copyFile, cp, mkdir, rename, rm, stat, utimes } from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { run } from './run.mjs';
import { linuxMedia } from './native.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const host = execFileSync('rustc', ['-vV'], { encoding: 'utf8' }).match(/^host: (.+)$/m)?.[1];
const target = process.argv[2] || host;
if (!target) throw new Error('Could not determine the Rust host target');
const ci = process.env.GITHUB_ACTIONS !== undefined;
const env = { ...process.env, CARGO_BUILD_JOBS: '6' };
// CI passes missing Apple secrets as empty strings; Tauri would try to sign with them instead of ad-hoc ("-").
for (const key of Object.keys(env)) if (key.startsWith('APPLE_') && !env[key]) delete env[key];
const options = { cwd: root, stdio: 'inherit', env };
const config = ['--target', target, '--config', join(root, 'src-tauri/tauri.bundle.conf.json')];
const version = ci && process.env.RELEASE_TAG ? process.env.RELEASE_TAG.replace(/^v/, '') : undefined;
const updater = ci && process.env.GITHUB_EVENT_NAME !== 'pull_request';
config.push('--config', JSON.stringify({ bundle: { createUpdaterArtifacts: updater }, ...(version ? { version } : {}) }));
const suffix = target.endsWith('-windows-msvc') ? '.exe' : '';
const sidecar = join(root, 'src-tauri', 'binaries', `tarcsweb-desktop-${target}${suffix}`);
const native = process.env.TARCSWEB_NATIVE_BIN
  ? resolve(process.env.TARCSWEB_NATIVE_BIN)
  : ci ? sidecar : join(root, 'desktop', 'target', ...(target === host ? [] : [target]), 'release', `tarcsweb-desktop${suffix}`);
if (!existsSync(native)) throw new Error(`Build the Native sidecar for ${target} before bundling: ${native}`);
const media = target.includes('linux') ? await linuxMedia(dirname(native), {
  requirePdfium: true,
  arch: target.startsWith('x86_64-') ? 'x64' : target.split('-')[0],
}) : {};
if (native !== sidecar) {
  const { atime, mtime } = await stat(native);
  await mkdir(dirname(sidecar), { recursive: true });
  await copyFile(native, sidecar);
  await chmod(sidecar, 0o755);
  await utimes(sidecar, atime, mtime);
}
const bundle = { externalBin: ['binaries/tarcsweb-node', 'binaries/tarcsweb-desktop'] };
if (target.includes('linux')) {
  const files = Object.fromEntries(Object.entries(media).map(([name, source]) => [`/usr/bin/${name}`, source]));
  bundle.linux = { deb: { files }, rpm: { files } };
}
config.push('--config', JSON.stringify({ bundle }));
const args = process.argv.slice(3);
const at = args.findIndex((a) => a === '--bundles' || a === '-b');
// Without --bundles, Tauri builds the Linux formats listed in tauri.conf.json, AppImage included.
const linuxDefaults = JSON.parse(readFileSync(join(root, 'src-tauri/tauri.conf.json'), 'utf8')).bundle.targets.filter((t) => ['deb', 'rpm', 'appimage'].includes(t));
const bundles = at < 0 ? linuxDefaults : args[at + 1].split(',');
const rest = at < 0 ? args : args.toSpliced(at, 2);
console.log('Preparing desktop build');
execFileSync(process.execPath, [join(root, 'scripts/tauri/fetch-node.mjs'), target], options);
execFileSync(process.execPath, [join(root, 'scripts/tauri/stage.mjs'), target], options);

if (!target.includes('linux') || !bundles?.includes('appimage')) {
  run('npx', ['@tauri-apps/cli@2', 'build', ...config, ...args], options);
} else {
  const others = bundles.filter((b) => b !== 'appimage');
  run('npx', ['@tauri-apps/cli@2', 'build', ...config, ...(others.length ? ['--bundles', others.join(',')] : ['--no-bundle']), ...rest], options);
  // linuxdeploy rewrites the rpath of every ELF in the AppDir, which breaks the Claude Code binary (it segfaults).
  // So the AppImage is bundled without it, then repacked with the untouched binary.
  const arch = target.startsWith('aarch64') ? 'arm64' : 'x64';
  const sdk = join('node_modules', '@anthropic-ai', `claude-agent-sdk-linux-${arch}`);
  const binary = join(root, 'src-tauri', 'resources', 'app', sdk, 'claude');
  const aside = join(root, 'src-tauri', '.claude-aside');
  const runtime = 'desktop/browser-host/runtime';
  const cef = join(root, 'src-tauri/resources/app', runtime);
  const cefAside = join(root, 'src-tauri/.cef-aside');
  const hasCef = existsSync(cef);
  const out = join(root, 'src-tauri', 'target', target, 'release', 'bundle');
  await rm(join(out, 'appimage'), { recursive: true, force: true });
  await rm(join(out, 'appimage_deb'), { recursive: true, force: true });
  await rename(binary, aside);
  try {
    if (hasCef) await rename(cef, cefAside);
    run('npx', ['@tauri-apps/cli@2', 'bundle', ...config, '--bundles', 'appimage', ...rest], options);
  } finally {
    await rename(aside, binary);
    if (hasCef && !existsSync(cef)) await rename(cefAside, cef);
  }
  const dir = join(out, 'appimage');
  const image = execFileSync('find', [dir, '-maxdepth', '1', '-name', '*.AppImage'], { encoding: 'utf8' }).trim();
  const appDir = execFileSync('find', [dir, '-maxdepth', '1', '-name', '*.AppDir'], { encoding: 'utf8' }).trim();
  const placed = join(appDir, 'usr', 'lib', 'tarcsweb', 'app', sdk, 'claude');
  await copyFile(binary, placed);
  await chmod(placed, 0o755);
  // Place the original libraries after linuxdeploy has finished rewriting ELF files.
  if (hasCef) await cp(cef, join(appDir, 'usr/lib/tarcsweb/app', runtime), { recursive: true });
  for (const [name, source] of Object.entries(media)) {
    const destination = join(appDir, 'usr/bin', name);
    await mkdir(dirname(destination), { recursive: true });
    await copyFile(source, destination);
  }
  await rm(image);
  const cache = join(process.env.XDG_CACHE_HOME || join(homedir(), '.cache'), 'tauri');
  const legacy = join(cache, 'linuxdeploy-plugin-appimage.AppImage');
  // Tauri CLI 2.13 caches the plugin per architecture; older CLIs kept it at the top level.
  const perArch = join(cache, `linuxdeploy-plugin-appimage-${arch === 'arm64' ? 'aarch64' : 'x86_64'}`, 'linuxdeploy-plugin-appimage.AppImage');
  const plugin = existsSync(perArch) ? perArch : legacy;
  execFileSync(plugin, ['--appimage-extract-and-run', '--appdir', appDir], {
    cwd: dir, stdio: 'inherit', env: { ...env, ARCH: arch === 'arm64' ? 'aarch64' : 'x86_64', LDAI_OUTPUT: image },
  });
  if (env.TAURI_SIGNING_PRIVATE_KEY) {
    // Repacking replaces the signed bytes, so sign the final AppImage again.
    const signingEnv = { ...env };
    if (existsSync(signingEnv.TAURI_SIGNING_PRIVATE_KEY)) {
      signingEnv.TAURI_SIGNING_PRIVATE_KEY = readFileSync(signingEnv.TAURI_SIGNING_PRIVATE_KEY, 'utf8');
    }
    delete signingEnv.TAURI_SIGNING_PRIVATE_KEY_PATH;
    run('npx', ['@tauri-apps/cli@2', 'signer', 'sign', image], { ...options, env: signingEnv });
  }
}
