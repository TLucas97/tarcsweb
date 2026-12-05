import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, lstatSync, readFileSync, readdirSync, readlinkSync } from 'node:fs';
import { join } from 'node:path';

export function snapshot(root) {
  const git = (...args) => execFileSync('git', args, { cwd: root, encoding: 'utf8' });
  const commit = git('rev-parse', 'HEAD').trim();
  const split = output => output.split('\0').filter(Boolean);
  const tracked = new Set(split(git('ls-files', '-z', '--cached')));
  const untracked = split(git('ls-files', '-z', '--others', '--exclude-standard'));
  const changed = new Set([...split(git('diff', '--no-renames', '--name-only', '-z', 'HEAD')), ...untracked]);
  const envFiles = readdirSync(join(root, 'web')).filter(file => /^\.env(?:\.|$)/.test(file)).map(file => `web/${file}`);
  for (const file of envFiles) if (!tracked.has(file)) changed.add(file);
  const files = [...new Set([...tracked, ...untracked, ...envFiles])].sort();
  const packages = /^(package\.json|pnpm-lock\.yaml|pnpm-workspace\.yaml|\.npmrc)$/;
  const inputs = {
    server: file => packages.test(file) || /^(server\/|mods\/tarcsweb\/|web\/src\/board\/|web\/src\/ui\/(?:[^/]+\.schema\.ts$|(?:check|schemas|fences|loose)\.ts$))/.test(file),
    web: file => packages.test(file) || /^(web\/|server\/(?:protocol\.ts$|board\/|runbar\/types\.ts$|stretch\.ts$)|vite\.config\.|tsconfig.*\.json$)/.test(file),
    tauri: file => /^(src-tauri\/(?:src\/|linux\/|icons\/|splash\/|capabilities\/|permissions\/|(?:Cargo\.(?:toml|lock)|build\.rs|tauri\.conf\.json)$)|\.cargo\/)/.test(file),
    native: file => /^(desktop\/(?:src\/|fonts\/|(?:Cargo\.(?:toml|lock))$)|web\/src\/styles\.css$|web\/public\/sounds\/|\.cargo\/)/.test(file),
  };
  const digests = new Map();
  return Object.fromEntries(Object.entries(inputs).map(([part, matches]) => {
    const paths = files.filter(matches);
    const hash = createHash('sha256');
    for (const file of paths) {
      if (!digests.has(file)) {
        const path = join(root, file);
        let digest = null;
        if (existsSync(path) || tracked.has(file)) {
          const stat = lstatSync(path, { throwIfNoEntry: false });
          if (stat?.isSymbolicLink()) digest = ['link', readlinkSync(path), existsSync(path) ? hashFile(path) : null];
          if (stat?.isFile()) digest = [stat.mode & 0o111, hashFile(path)];
        }
        digests.set(file, digest);
      }
      if (digests.get(file) !== null) hash.update(JSON.stringify([file, digests.get(file)]));
    }
    return [part, {
      files: paths.filter(file => digests.get(file) !== null),
      version: { part, commit, dirty: paths.some(file => changed.has(file)), fingerprint: hash.digest('hex') },
    }];
  }));
}

function hashFile(path) {
  return createHash('sha256').update(readFileSync(path)).digest('hex');
}
