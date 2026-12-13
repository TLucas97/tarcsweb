import { realpath, stat } from 'node:fs/promises';
import { basename, dirname, extname, isAbsolute, resolve } from 'node:path';
import { launch } from './appWindow.ts';
import { inside, sessionFileDir } from './files.ts';
import { tr } from './i18n.ts';
import { contentRoot } from './content/paths.ts';

// Only media goes to the default app: a link named like a video could otherwise open a runnable .desktop file.
const MEDIA = new Set(['.mp4', '.webm', '.mov', '.mkv', '.mp3', '.wav', '.pdf', '.png', '.jpg', '.jpeg', '.gif', '.webp']);

export async function openLocal(cwd: string, mediaIds: (string | null | undefined)[], path: string) {
  const outside = tr('The file is outside this session');
  if (!isAbsolute(path) && /^[a-z][a-z\d+.-]*:/i.test(path)) return outside;
  const full = resolve(cwd, path);
  const real = await realpath(full).catch(() => null);
  if (!real || !MEDIA.has(extname(real).toLowerCase())) return tr('Could not open the file');

  const within = (root: string, canonical: string) =>
    (inside(root, full) || inside(canonical, full)) && inside(canonical, real);
  const project = await realpath(cwd).catch(() => null);
  // The app's own content folder holds the posts, slides and takes the content skills deliver.
  const content = await realpath(contentRoot).catch(() => null);
  let allowed = (!!project && within(resolve(cwd), project)) || (!!content && within(contentRoot, content));
  if (!allowed) {
    for (const id of new Set(mediaIds)) {
      const dir = id && sessionFileDir(id);
      if (!dir) continue;
      // Resolve the storage parent so a symlink in place of a session folder cannot grant access.
      const parent = await realpath(dirname(dir)).catch(() => null);
      if (parent && within(dir, resolve(parent, basename(dir)))) {
        allowed = true;
        break;
      }
    }
  }
  if (!allowed) return outside;
  if (!(await stat(real).catch(() => null))?.isFile()) return tr('Could not open the file');
  // Explorer hands a file to its default app without a shell, so the path is never parsed as a command.
  return launch(process.platform === 'darwin' ? 'open' : process.platform === 'win32' ? 'explorer.exe' : 'xdg-open', [real]);
}
