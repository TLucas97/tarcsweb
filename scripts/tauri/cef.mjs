import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createReadStream, existsSync } from 'node:fs';
import { chmod, copyFile, cp, mkdir, mkdtemp, readdir, rename, rm, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const version = '158.0.7+g8900448+chromium-158.0.8127.108';
const archives = {
  'x86_64-unknown-linux-gnu': ['linux64', 'c3000d1c405d083ecc8607908a1c211a1ea069c208a129de32d1fdf462381085'],
  'x86_64-pc-windows-msvc': ['windows64', '023833365c59078555fc083642083dfdd047213bc91f2fbf54074089bfc3e9af'],
};
const windows = process.platform === 'win32';
const cache = join(windows ? process.env.LOCALAPPDATA || join(homedir(), 'AppData/Local') : process.env.XDG_CACHE_HOME || join(homedir(), '.cache'), 'tarcsweb/cef-build');
const root = resolve(import.meta.dirname, '../..');

async function distribution(platform, digest) {
  const dist = join(cache, digest);
  if (existsSync(join(dist, 'archive.json'))) return dist;
  await mkdir(cache, { recursive: true });
  const scratch = await mkdtemp(join(cache, 'download-'));
  try {
    const name = `cef_binary_${version}_${platform}_minimal.tar.bz2`;
    const archive = join(scratch, name);
    const contents = join(scratch, 'cef');
    await mkdir(contents);
    execFileSync(windows ? 'curl.exe' : 'curl', ['-q', '-fsSL', '--proto', '=https', '--retry', '2',
      '--max-time', '600', '-o', archive, 'https://cef-builds.spotifycdn.com/' + encodeURIComponent(name)], { stdio: 'inherit' });
    const sha256 = createHash('sha256');
    const sha1 = createHash('sha1');
    for await (const chunk of createReadStream(archive)) {
      sha256.update(chunk);
      sha1.update(chunk);
    }
    if (sha256.digest('hex') !== digest) throw new Error(`CEF SHA-256 mismatch for ${name}`);
    const tar = windows ? join(process.env.SystemRoot, 'System32/tar.exe') : 'tar';
    execFileSync(tar, ['-xf', archive, '--strip-components=1', '-C', contents], { stdio: 'inherit' });
    // cef-dll-sys expects the flattened download-cef layout and its archive descriptor.
    for (const folder of ['Release', 'Resources']) {
      const from = join(contents, folder);
      for (const file of await readdir(from)) await rename(join(from, file), join(contents, file));
    }
    // Cargo also copies this library into its target directory.
    if (!windows) execFileSync('strip', ['--strip-unneeded', join(contents, 'libcef.so')]);
    await writeFile(join(contents, 'archive.json'), JSON.stringify({ name, type: 'minimal', sha1: sha1.digest('hex') }));
    await rename(contents, dist);
    return dist;
  } finally {
    await rm(scratch, { recursive: true, force: true });
  }
}

export async function installCef(app, target) {
  if (!archives[target]) return;
  const [platform, digest] = archives[target];
  const dist = await distribution(platform, digest);
  // MSVC needs room for CMake's long libcef_dll_wrapper object names.
  const output = windows ? join(process.env.LOCALAPPDATA || homedir(), 'tw-cef') : join(cache, 'target');
  const release = join(output, target, 'release');
  const env = { ...process.env, CEF_PATH: dist };
  if (windows) {
    env.RUSTFLAGS = '-C target-feature=+crt-static';
    env.CMAKE_POLICY_DEFAULT_CMP0091 = 'NEW';
    env.CMAKE_MSVC_RUNTIME_LIBRARY = 'MultiThreaded';
  }
  execFileSync('cargo', ['build', '--locked', '--release', '-j', '2', '--target', target, '--target-dir', output,
    '--manifest-path', join(root, 'desktop/browser-host/Cargo.toml'), ...(windows ? ['--lib'] : ['--bin', 'browser-host'])],
  { env, stdio: 'inherit' });
  const runtime = join(app, 'desktop/browser-host/runtime');
  await mkdir(runtime, { recursive: true });
  for (const file of ['LICENSE.txt', 'CREDITS.html', 'icudtl.dat', 'v8_context_snapshot.bin', 'resources.pak',
    'chrome_100_percent.pak', 'chrome_200_percent.pak', 'vk_swiftshader_icd.json',
    ...(windows ? ['libcef.dll', 'chrome_elf.dll', 'd3dcompiler_47.dll', 'dxcompiler.dll', 'vk_swiftshader.dll', 'vulkan-1.dll']
      : ['libcef.so', 'libvk_swiftshader.so', 'libvulkan.so.1'])]) {
    await copyFile(join(dist, file), join(runtime, file));
  }
  await cp(join(dist, 'locales'), join(runtime, 'locales'), { recursive: true });
  if (windows) {
    await copyFile(join(dist, 'bootstrapc.exe'), join(runtime, 'browser-host.exe'));
    await copyFile(join(release, 'browser_host.dll'), join(runtime, 'browser-host.dll'));
  } else {
    const bin = join(runtime, 'browser-host');
    await copyFile(join(release, 'browser-host'), bin);
    execFileSync('strip', ['--strip-unneeded', bin]);
    await chmod(bin, 0o755);
    execFileSync('chmod', ['-R', 'a+rX', runtime]);
  }
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) {
  await installCef(resolve(process.argv[2]), process.argv[3]);
}
