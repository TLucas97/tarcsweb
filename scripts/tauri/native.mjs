import { execFile } from 'node:child_process';
import { createHash } from 'node:crypto';
import { constants, existsSync, readdirSync, statSync } from 'node:fs';
import { copyFile, mkdir, mkdtemp, readFile, rename, rm } from 'node:fs/promises';
import { homedir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { promisify } from 'node:util';

const run = promisify(execFile);
const pdfiumVersion = '160.0.8179.0';
const pdfiumPins = {
  'linux-x64': 'b4766a6bf2856efbcc6c3cc7d6ae9022bdc6bb36ddc1acdd92d1f1873f773f4b',
  'win-x64': '836a77c9053f624839c66010cddea7b675628a36b8831d2330178bb169d241b6',
  'win-arm64': '9c659bf0cd9bdefcbf7ec0e4b1675c2961e0fdfd4ce097b411efd9742832fe06',
  'mac-arm64': '44b7c6f55dd33454d0909728bd0adf6c86a8e141b36f07a6b6f50e228e1dfb46',
  'mac-x64': 'b29bbfe37efcad5b443fa3556c0485ec96fc1992d5b19d84df49d48fbed1d0d2',
};
const pdfiumPlatforms = {
  linux: { name: 'linux', member: 'lib/libpdfium.so', destination: 'lib/libpdfium.so' },
  win32: { name: 'win', member: 'bin/pdfium.dll', destination: 'pdfium.dll' },
  darwin: { name: 'mac', member: 'lib/libpdfium.dylib', destination: 'libpdfium.dylib' },
};
const mediaPlugins = {
  linux: 'libtarcsweb_media.so',
  win32: 'tarcsweb_media.dll',
  darwin: 'libtarcsweb_media.dylib',
};

export function pdfiumFiles(source = process.env.TARCSWEB_PDFIUM, platform = process.platform) {
  if (!source) return {};
  const library = resolve(source);
  let directory = dirname(library);
  if (['bin', 'lib'].includes(basename(directory)) && !existsSync(join(directory, 'LICENSE'))) {
    directory = dirname(directory);
  }
  const files = {};
  for (const [name, path] of Object.entries({
    [pdfiumPlatforms[platform].destination]: library,
    'lib/LICENSE': join(directory, 'LICENSE'),
  })) {
    const stat = statSync(path, { throwIfNoEntry: false });
    if (stat?.isFile() && stat.size) files[name] = path;
  }
  const notices = join(directory, 'licenses');
  if (existsSync(notices)) {
    for (const entry of readdirSync(notices, { withFileTypes: true })) {
      if (entry.isFile()) files[`lib/licenses/${entry.name}`] = join(notices, entry.name);
    }
  }
  return files;
}

async function cachedPdfium(platform, target, member, url, digest) {
  const home = homedir();
  const base = platform === 'win32' ? process.env.LOCALAPPDATA || join(home, 'AppData/Local')
    : platform === 'darwin' ? join(home, 'Library/Caches')
    : process.env.XDG_CACHE_HOME || join(home, '.cache');
  const cache = resolve(base, 'tarcsweb', 'pdfium', pdfiumVersion);
  const installed = join(cache, target);
  const library = join(installed, member);
  if (existsSync(library)) return library;

  await mkdir(cache, { recursive: true });
  const scratch = await mkdtemp(join(cache, '.download-'));
  try {
    const archive = join(scratch, 'pdfium.tgz');
    await run('curl', ['-q', '--fail', '--silent', '--show-error', '--location', '--proto', '=https',
      '--proto-redir', '=https', '--connect-timeout', '10', '--max-time', '60', '--output', archive, url]);
    const actual = createHash('sha256').update(await readFile(archive)).digest('hex');
    if (actual !== digest) throw new Error(`downloaded archive has SHA-256 ${actual}`);

    const contents = join(scratch, 'contents');
    await mkdir(contents);
    // Windows' own bsdtar: a GNU tar from Git Bash reads "C:" in a path as a remote host.
    const tar = process.platform === 'win32' ? join(process.env.SystemRoot || 'C:\\Windows', 'System32', 'tar.exe') : 'tar';
    await run(tar, ['-xzf', archive, '-C', contents, member, 'LICENSE', 'licenses']);
    // Publish a complete cache entry so concurrent builds can share it.
    try {
      await rename(contents, installed);
    } catch (error) {
      if (!existsSync(library)) throw error;
    }
    return library;
  } finally {
    await rm(scratch, { recursive: true, force: true });
  }
}

async function pdfiumMedia({ requirePdfium = false, arch = process.arch, platform = process.platform, report = console.warn } = {}) {
  const info = pdfiumPlatforms[platform];
  const target = `${info?.name}-${arch}`;
  const digest = pdfiumPins[target];
  try {
    if (!digest) throw new Error(`no ${platform} ${arch} PDFium asset is pinned`);
    const url = `https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F8179/pdfium-${target}.tgz`;
    const source = process.env.TARCSWEB_PDFIUM || await cachedPdfium(platform, target, info.member, url, digest);
    const files = pdfiumFiles(source, platform);
    if (!files[info.destination] || !files['lib/LICENSE'] || !files['lib/licenses/pdfium.txt']) {
      throw new Error(`missing library or license files for ${source}`);
    }
    return files;
  } catch (error) {
    const detail = (error.stderr?.trim() || error.message).replace(/\r?\n/g, ' ');
    const message = `PDFium unavailable: ${detail}. Set TARCSWEB_PDFIUM to the extracted library with LICENSE and licenses/ from the archive.`;
    if (requirePdfium || process.env.CI || process.env.GITHUB_ACTIONS) throw new Error(message);
    report(`Warning: ${message}\n`);
    return {};
  }
}

export async function linuxMedia(directory, options) {
  const plugin = join(directory, 'libtarcsweb_media.so');
  if (!existsSync(plugin)) throw new Error(`Missing native media plugin: ${plugin}`);
  return { 'libtarcsweb_media.so': plugin, ...await pdfiumMedia({ ...options, platform: 'linux' }) };
}

async function installFiles(files, destination) {
  for (const [name, path] of Object.entries(files)) {
    const target = join(destination, name);
    await mkdir(dirname(target), { recursive: true });
    await copyFile(path, target, constants.COPYFILE_FICLONE);
  }
}

export async function installNative(source, destination, options) {
  const platform = options?.platform ?? process.platform;
  const binary = platform === 'win32' ? 'tarcsweb-desktop.exe' : 'tarcsweb-desktop';
  const media = platform === 'linux' ? await linuxMedia(source, options) : {
    [mediaPlugins[platform]]: join(source, mediaPlugins[platform]),
    ...await pdfiumMedia(options),
  };
  await installFiles({ [binary]: join(source, binary), ...media }, destination);
  if (platform === 'win32') {
    const icon = fileURLToPath(new URL('../../src-tauri/icons/128x128.png', import.meta.url));
    await installFiles({ 'toast.png': icon }, destination);
  }
  if (media[pdfiumPlatforms[platform]?.destination]) {
    options?.report?.(`Installed PDFium ${pdfiumVersion}\n`);
  }
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url
    && process.env.TAURI_ENV_PLATFORM !== 'linux') {
  const platform = { windows: 'win32', darwin: 'darwin', linux: 'linux' }[process.env.TAURI_ENV_PLATFORM];
  const arch = { x86_64: 'x64', aarch64: 'arm64' }[process.env.TAURI_ENV_ARCH];
  if (!platform || !arch) throw new Error('Missing or unsupported Tauri platform or architecture');
  const files = await pdfiumMedia({ requirePdfium: true, platform, arch });
  const destination = fileURLToPath(new URL('../../src-tauri/resources/pdfium/', import.meta.url));
  await rm(destination, { recursive: true, force: true });
  if (platform === 'darwin') {
    await installFiles({ 'libpdfium.dylib': files['libpdfium.dylib'] }, join(destination, '../pdfium-macos'));
    delete files['libpdfium.dylib'];
  }
  await installFiles(files, destination);
  const root = fileURLToPath(new URL('../../', import.meta.url));
  const plugin = mediaPlugins[platform];
  const target = process.env.TAURI_ENV_TARGET_TRIPLE;
  const custom = process.env.TARCSWEB_NATIVE_BIN;
  const release = join(root, 'desktop/target');
  const source = [
    custom && join(dirname(resolve(custom)), plugin),
    target && join(release, target, 'release', plugin),
    join(release, 'release', plugin),
  ].find(path => path && existsSync(path));
  if (!source) throw new Error(`Missing native media plugin: ${plugin}`);
  await installFiles({ [plugin]: source }, join(destination, '../video'));
}
