import { spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { closeSync, constants, createWriteStream, existsSync, mkdirSync, openSync, writeSync } from 'node:fs';
import { copyFile, mkdir, mkdtemp, readFile, realpath, rename, rm, symlink, writeFile } from 'node:fs/promises';
import { createConnection, createServer } from 'node:net';
import { homedir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { setTimeout } from 'node:timers/promises';
import { snapshot } from './versions.mjs';

const script = fileURLToPath(import.meta.url);
const root = resolve(dirname(script), '../..');
const args = process.argv.slice(2);
const prefixArg = args.indexOf('--prefix');
const prefix = resolve(prefixArg < 0 ? join(process.env.XDG_DATA_HOME || join(homedir(), '.local/share'), 'tarcsweb/source') : args[prefixArg + 1]);
const runtime = process.env.XDG_RUNTIME_DIR || prefix;
const socketPath = join(runtime, `tarcsweb-${createHash('sha256').update(prefix).digest('hex').slice(0, 16)}.sock`);
const logPath = join(prefix, 'rebuild.log');
const statusPath = join(prefix, 'build-status.json');
const active = join(prefix, 'current');
const pending = join(prefix, 'pending');
const gpuiBuildLock = process.env.TARCSWEB_GPUI_BUILD_LOCK || join(prefix, '.gpui-build.lock');
// The shell itself gives its server 90 seconds.
const READY_MS = 120_000;
const buildEnv = {
  ...process.env,
  PATH: [dirname(process.execPath), join(homedir(), '.cargo/bin'), process.env.PATH].join(':'),
  CARGO_TERM_COLOR: 'never',
};
const checkServer = `
  import { readFileSync } from 'node:fs';
  import { stripTypeScriptTypes } from 'node:module';
  for (const file of process.argv.slice(1)) {
    try {
      stripTypeScriptTypes(readFileSync(file, 'utf8'));
    } catch (error) {
      throw new Error(file + ': ' + error.message);
    }
  }
`;

async function installed(link = active) {
  try {
    const dir = await realpath(link);
    if (dirname(dir) !== await realpath(prefix) || !basename(dir).startsWith('build-')) {
      throw new Error('Current install is outside the launcher prefix');
    }
    const versions = JSON.parse(await readFile(join(dir, 'versions.json'), 'utf8'));
    return { dir, versions };
  } catch (error) {
    if (error.code === 'ENOENT') return null;
    throw error;
  }
}

function changes(inputs, current, force) {
  return Object.keys(inputs).filter(part => force
    || inputs[part].version.fingerprint !== current?.versions[part]?.fingerprint
    || (part === 'native' && current?.dir && process.arch === 'x64'
      && !existsSync(join(current.dir, 'native/lib/libpdfium.so'))));
}

function run(command, cli, cwd, report) {
  return new Promise((done, reject) => {
    const child = spawn(command, cli, { cwd, env: buildEnv, stdio: ['ignore', 'pipe', 'pipe'] });
    for (const stream of [child.stdout, child.stderr]) {
      stream.setEncoding('utf8');
      stream.on('data', report);
    }
    child.once('error', reject);
    child.once('close', (code, signal) => code === 0 ? done() : reject(new Error(`${command} exited with ${signal || code}`)));
  });
}

// Rename a fresh link atomically so readers always see a complete generation.
async function pointTo(dir, destination) {
  const link = join(dir, 'next');
  await symlink(basename(dir), link);
  await rename(link, destination);
}

async function refreshVersions(install, inputs) {
  const versions = Object.fromEntries(Object.entries(inputs).map(([part, { version }]) =>
    [part, { ...version, builtAt: install.versions[part].builtAt }]));
  if (Object.keys(versions).every(part => versions[part].commit === install.versions[part].commit
    && versions[part].dirty === install.versions[part].dirty)) return;
  const manifest = join(install.dir, 'versions.json');
  await writeFile(`${manifest}.next`, JSON.stringify(versions, null, 2));
  await rename(`${manifest}.next`, manifest);
  install.versions = versions;
}

async function copy(source, destination) {
  await mkdir(dirname(destination), { recursive: true });
  await copyFile(source, destination, constants.COPYFILE_FICLONE);
}

async function build(inputs, parts, current, force, report, reportPdfium) {
  const dir = await mkdtemp(join(prefix, 'build-'));
  const versions = {};
  let part;
  try {
    if (parts.includes('server') || parts.includes('web')) {
      const lock = await readFile(join(root, 'pnpm-lock.yaml'));
      const installedLock = await readFile(join(root, 'node_modules/.pnpm/lock.yaml'));
      if (!lock.equals(installedLock)) throw new Error('Run pnpm install in the checkout before building');
    }
    for (part of Object.keys(inputs)) {
      const destination = join(dir, part);
      if (!parts.includes(part)) {
        await run('cp', ['-al', join(current.dir, part), destination], root, report);
        versions[part] = current.versions[part];
        continue;
      }
      report(`Building ${part}…\n`);
      await mkdir(destination);
      if (part === 'server') {
        for (const file of inputs.server.files.filter(file => file.includes('/') || file === 'package.json')) {
          await copy(join(root, file), join(destination, file));
        }
        await run('cp', ['-a', '--reflink=auto', await realpath(join(root, 'node_modules')), join(destination, 'node_modules')], root, report);
        await copy(process.execPath, join(destination, 'tarcsweb-node'));
        const files = inputs.server.files.filter(file => file.endsWith('.ts'));
        await run(join(destination, 'tarcsweb-node'), ['--input-type=module', '-e', checkServer, ...files], destination, report);
        if (process.platform === 'linux' && process.arch === 'x64') {
          try {
            await run('flock', [gpuiBuildLock, process.execPath, 'scripts/tauri/cef.mjs', destination, 'x86_64-unknown-linux-gnu'], root, report);
          } catch (error) {
            await rm(join(destination, 'desktop/browser-host/runtime'), { recursive: true, force: true });
            report(`CEF unavailable, using Chrome: ${error.message}\n`);
          }
        }
      } else if (part === 'web') {
        await run(process.execPath, ['node_modules/vite/bin/vite.js', 'build', '--outDir', destination], root, report);
      } else if (part === 'tauri') {
        const rust = spawnSync('rustc', ['-vV'], { encoding: 'utf8', env: buildEnv });
        const target = rust.stdout?.match(/^host: (.+)$/m)?.[1];
        if (!target) throw new Error('Could not determine the Rust host target');
        await run('cargo', ['build', '--release', '--offline', '--locked', '-j', '2', '--target', target], join(root, 'src-tauri'), report);
        await copy(join(root, 'src-tauri/target', target, 'release/tarcsweb'), join(destination, 'tarcsweb'));
      } else {
        let source = join(root, 'desktop/target/release');
        if (!force && inputs.native.version.fingerprint === current?.versions.native?.fingerprint) {
          source = join(current.dir, 'native');
        } else {
          await run('flock', [gpuiBuildLock, 'cargo', 'build', '--release', '--offline', '-j', '2'], join(root, 'desktop'), report);
        }
        // A long-running supervisor must use the installer from the checkout it just built.
        const nativeModule = new URL('./native.mjs', import.meta.url);
        nativeModule.searchParams.set('build', inputs.native.version.fingerprint);
        const { installNative } = await import(nativeModule);
        await installNative(source, destination, { report: reportPdfium });
      }
      versions[part] = { ...inputs[part].version, builtAt: new Date().toISOString() };
    }
    const latest = snapshot(root);
    if (changes(latest, { versions }, false).length) throw new Error('The checkout changed during the build. Launch again to rebuild it.');
    for (const part of Object.keys(versions)) versions[part] = { ...latest[part].version, builtAt: versions[part].builtAt };
    await writeFile(join(dir, 'versions.json'), JSON.stringify(versions, null, 2));
    return { dir, versions };
  } catch (error) {
    await rm(dir, { recursive: true, force: true });
    throw new Error(`${part ? `${part}: ` : ''}${error.message}`, { cause: error });
  }
}

async function supervise() {
  let current = await installed();
  let app;
  let building = false;
  let closing = false;
  let server;
  let lastStatus;
  const requests = new Set();
  const appLog = openSync(join(prefix, 'launcher.log'), 'a');
  const send = message => app?.child.stdin.write(JSON.stringify(message) + '\n');

  function start() {
    const env = {
      ...buildEnv,
      TARCSWEB_INSTALL: current.dir,
      TARCSWEB_SOURCE_DIR: root,
      TARCSWEB_LAUNCH_SOCKET: socketPath,
      TARCSWEB_BUILD_STATUS: statusPath,
    };
    const child = spawn(join(current.dir, 'tauri/tarcsweb'), [], { cwd: current.dir, env, stdio: ['pipe', appLog, appLog] });
    child.stdin.on('error', () => {});
    const exited = new Promise(done => {
      child.once('error', error => { console.error(error.message); done(); });
      child.once('exit', done);
    });
    const running = { child, exited };
    app = running;
    void exited.then(() => {
      if (app !== running) return;
      app = undefined;
      if (!building) stop();
    });
  }

  function stop() {
    if (closing) return;
    closing = true;
    if (app) send({ command: 'quit' });
    server?.close();
  }

  // The shell owns the server PID reported by /api/identity.
  async function started(running) {
    const port = Number(process.env.TARCSWEB_PORT) || 24816;
    const deadline = Date.now() + READY_MS;
    let lastPid;
    while (app === running && !closing && Date.now() < deadline) {
      let readyPid;
      try {
        const reply = await fetch(`http://127.0.0.1:${port}/api/identity`, {
          redirect: 'error', signal: AbortSignal.timeout(2000),
        });
        const identity = await reply.json();
        const pid = identity.managedDesktop?.pid;
        if (reply.ok && identity.app === 'tarcsweb' && Number.isSafeInteger(pid) && pid > 0) {
          const stat = await readFile(`/proc/${pid}/stat`, 'utf8');
          const [state, parent] = stat.slice(stat.lastIndexOf(')') + 2).split(' ');
          if (state !== 'Z' && Number(parent) === running.child.pid) readyPid = pid;
        }
      } catch {
        // The server or its process can disappear while probing.
      }
      if (readyPid && readyPid === lastPid) return app === running && !closing;
      lastPid = readyPid;
      await Promise.race([running.exited, setTimeout(500)]);
    }
    return false;
  }

  async function launch(force, buildOnly = false) {
    building = true;
    const previous = current;
    let prepared;
    let splash;
    let log;
    let tail = '';
    let diagnostic;
    let phase = 'idle';
    let lastProgress = 0;
    const status = (phaseName, message, path = logPath) => {
      lastStatus = { phase: phaseName, message, logPath: path };
      const line = JSON.stringify(lastStatus) + '\n';
      for (const request of requests) request.write(line);
      send({ status: lastStatus });
    };
    // The status file reaches Settings: the next shell reports it once its server is ready.
    const fail = async (message, path = logPath) => {
      phase = 'failed';
      await writeFile(`${statusPath}.next`, JSON.stringify({ phase, message, logPath: path }), { mode: 0o600 });
      await rename(`${statusPath}.next`, statusPath);
      console.error(message);
      status(phase, message, path);
    };
    const progress = chunk => {
      log.write(chunk);
      diagnostic ??= chunk.match(/^error(?:\[[^\]]+\])?: (?!could not compile).+/m)?.[0].slice(0, 1000);
      const message = chunk.trim().split(/[\r\n]+/).at(-1)?.slice(0, 1000);
      if (!message) return;
      tail = message;
      if (Date.now() - lastProgress < 250) return;
      lastProgress = Date.now();
      status('building', tail);
      splash?.stdin.write(`# ${tail}\n`);
    };
    try {
      const inputs = snapshot(root);
      prepared = await installed(pending);
      if (prepared && prepared.dir === previous?.dir) {
        await rm(pending, { force: true });
        prepared = null;
      }
      const base = prepared ?? current;
      const stale = changes(inputs, base, force);
      if (stale.length) {
        log = createWriteStream(logPath, { flags: 'w' });
        log.on('error', error => console.error(error.message));
        if ((!app || !force) && !args.includes('--no-splash') && (process.env.WAYLAND_DISPLAY || process.env.DISPLAY)) {
          splash = spawn('zenity', ['--progress', '--pulsate', '--auto-close', '--no-cancel',
            '--title=tarcsweb', '--text=Building tarcsweb…'], { stdio: ['pipe', 'ignore', 'ignore'] });
          splash.on('error', () => {});
          splash.stdin.on('error', () => {});
        }
        progress(`Building ${stale.join(', ')}…\n`);
        current = await build(inputs, stale, base, force, progress, message => {
          writeSync(appLog, message);
          progress(message);
        });
      } else {
        await refreshVersions(base, inputs);
        if (prepared) current = prepared;
      }
      await rm(statusPath, { force: true });
      if (lastStatus?.phase === 'failed') send({ status: { phase: 'idle' } });
      lastStatus = undefined;
      phase = 'ready';
    } catch (error) {
      const details = diagnostic || tail;
      log?.write(`${error.message}\n`);
      await fail(`${error.message}${details ? `: ${details}` : ''}`);
    } finally {
      log?.end();
      splash?.stdin.end('100\n');
    }

    let fresh;
    if (!closing && !buildOnly && current) {
      if (current !== previous && app) {
        phase = 'restarting';
        status(phase, 'Restarting tarcsweb…');
        const old = app;
        app = undefined;
        old.child.stdin.end(JSON.stringify({ command: 'quit' }) + '\n');
        await old.exited;
      }
      if (!closing) {
        if (!app) {
          start();
          if (current !== previous) fresh = app;
        } else if (!force) send({ command: 'focus' });
      }
    }
    if (fresh && !await started(fresh) && !closing) {
      const failed = current;
      const exited = app !== fresh;
      if (!exited) {
        app = undefined;
        fresh.child.stdin.end(JSON.stringify({ command: 'quit' }) + '\n');
        if (!await Promise.race([fresh.exited.then(() => true), setTimeout(15_000, false)])) fresh.child.kill('SIGTERM');
        await fresh.exited;
      }
      current = previous;
      if (failed.dir === prepared?.dir) await rm(pending, { force: true });
      await rm(failed.dir, { recursive: true, force: true });
      const reason = exited ? 'exited before it was ready' : `was not ready within ${READY_MS / 1000} seconds`;
      await fail(`The new build ${reason}${previous ? '; the previous build was restored' : ''}`,
        join(prefix, 'launcher.log'));
      if (current) start();
    }
    if (current !== previous && !closing) {
      await pointTo(current.dir, buildOnly ? pending : active);
      if (!buildOnly) {
        await rm(pending, { force: true });
        if (previous) await rm(previous.dir, { recursive: true, force: true });
      }
      if (prepared && prepared !== current) await rm(prepared.dir, { recursive: true, force: true });
    }
    for (const request of requests) request.end(JSON.stringify(lastStatus ?? { phase }) + '\n');
    requests.clear();
    building = false;
    if (buildOnly || !current) {
      if (phase === 'failed') process.exitCode = 1;
      stop();
    } else if (!app) stop();
  }

  if (args.includes('--prepare')) {
    try {
      await launch(args.includes('--force'), true);
    } finally {
      closeSync(appLog);
    }
    return;
  }

  await rm(socketPath, { force: true });
  server = createServer(connection => {
    connection.on('error', () => {});
    connection.setTimeout(2000, () => connection.destroy());
    connection.once('data', data => {
      connection.setTimeout(0);
      const command = data.toString().trim();
      if (closing || (command !== 'launch' && command !== 'rebuild')) return connection.end();
      if (building && command === 'rebuild') {
        return connection.end(JSON.stringify({ phase: 'failed', message: 'A build is already running.' }) + '\n');
      }
      requests.add(connection);
      connection.once('close', () => requests.delete(connection));
      if (building && lastStatus) connection.write(JSON.stringify(lastStatus) + '\n');
      if (!building) void launch(command === 'rebuild').catch(fatal);
    });
  });
  server.on('error', fatal);
  server.once('close', () => closeSync(appLog));
  process.on('SIGINT', stop);
  process.on('SIGTERM', stop);
  server.listen(socketPath, () => void launch(args.includes('--force')).catch(fatal));
}

async function forward() {
  for (let attempt = 0; attempt < 20; attempt++) {
    try {
      return await new Promise((done, reject) => {
        const connection = createConnection(socketPath, () => connection.write(args.includes('--force') ? 'rebuild\n' : 'launch\n'));
        connection.once('error', reject);
        connection.on('data', chunk => process.stdout.write(chunk));
        connection.once('end', done);
      });
    } catch (error) {
      if (!['ENOENT', 'ECONNREFUSED'].includes(error.code)) throw error;
      await setTimeout(100);
    }
  }
  throw new Error('The launcher is busy. Try again when the current build finishes.');
}

function fatal(error) {
  console.error(error.message);
  process.exitCode = 1;
}

try {
  if (process.platform !== 'linux') throw new Error('Source launcher is supported only on Linux');
  if (args.includes('--plan')) {
    console.log(JSON.stringify({ rebuild: changes(snapshot(root), await installed(pending) ?? await installed(), args.includes('--force')) }));
  } else if (args.includes('--supervise')) {
    await supervise();
  } else {
    process.umask(0o077);
    mkdirSync(prefix, { recursive: true });
    const worker = spawn('flock', ['-n', '-E', '73', join(prefix, 'launcher.lock'), process.execPath, script, ...args, '--supervise'], {
      env: buildEnv, stdio: 'inherit',
    });
    const code = await new Promise((done, reject) => {
      worker.once('error', reject);
      worker.once('exit', (code, signal) => done(code ?? (signal ? 1 : 0)));
    });
    if (code === 73) {
      if (args.includes('--prepare')) throw new Error('Quit the running launcher before using --prepare.');
      await forward();
    } else {
      process.exitCode = code;
    }
  }
} catch (error) {
  fatal(error);
}
