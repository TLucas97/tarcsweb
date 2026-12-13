import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { createInterface } from 'node:readline';
import { WebSocket, WebSocketServer } from 'ws';

const [pkg, ...args] = process.argv.slice(2);
const playwright = pkg.startsWith('@playwright/');
const endpoint = new URL(args[1]);
const control = new URL(process.env.CW_PANEL_URL);
control.searchParams.set('adapter', playwright ? 'playwright' : 'devtools');
control.searchParams.set('key', process.env.CW_PANEL_KEY);
control.searchParams.set('session', process.env.CW_PANEL_SESSION);
const origin = process.env.CW_PANEL_ORIGIN;
const local = process.env[playwright ? 'CW_PANEL_PLAYWRIGHT' : 'CW_PANEL_DEVTOOLS'];
for (const name of Object.keys(process.env)) if (name.startsWith('CW_PANEL_')) delete process.env[name];

let call;
let probe;
let selected;
const handles = new Map();
function invalidate() {
  handles.clear();
  selected = undefined;
}

// A private endpoint per stdio process associates flattened CDP sessions with this MCP's page handles.
const bridge = createServer(async (req, res) => {
  if (req.headers.origin || req.headers.host !== address || !req.url.startsWith('/json')) return res.writeHead(403).end();
  try {
    const upstream = await fetch(endpoint.origin + req.url);
    res.writeHead(upstream.status, { 'content-type': 'application/json' });
    res.end((await upstream.text()).replaceAll(endpoint.host, address));
  } catch {
    res.writeHead(502).end();
  }
});
const sockets = new WebSocketServer({ server: bridge, maxPayload: 256 << 20,
  verifyClient: ({ req }) => !req.headers.origin && req.headers.host === address && req.url.startsWith('/devtools/') });
sockets.on('connection', (down, req) => {
  const up = new WebSocket('ws://' + endpoint.host + req.url, { maxPayload: 256 << 20 });
  const sessions = new Map();
  const creates = new Set();
  down.on('error', () => up.terminate());
  up.on('error', () => down.terminate());
  down.on('close', () => up.close());
  up.on('close', () => { invalidate(); down.close(); });
  const ready = once(up, 'open').then(() => true, () => false);
  up.on('message', raw => {
    const { method, params, id, result } = JSON.parse(raw);
    if (method === 'Target.attachedToTarget' && params.targetInfo.type === 'page') {
      sessions.set(params.sessionId, params.targetInfo.targetId);
    }
    if (method === 'Target.detachedFromTarget') sessions.delete(params.sessionId);
    if (method === 'Target.targetDestroyed') {
      handles.clear();
      if (selected === params.targetId) selected = undefined;
    }
    if (creates.delete(id) && result?.targetId) {
      selected = result.targetId;
      handles.clear();
    }
    if (down.readyState === WebSocket.OPEN) down.send(raw.toString());
  });
  down.on('message', async raw => {
    if (!await ready) return;
    const { method, params, id, sessionId } = JSON.parse(raw);
    const target = params?.targetId ?? sessions.get(sessionId);
    const respond = result => down.send(JSON.stringify({ id, sessionId, result }));
    try {
      if (method === 'Page.bringToFront' || method === 'Target.activateTarget') {
        if (probe) {
          probe.id = target;
          return respond({});
        }
        if (call && target) {
          await call.request('touch', { id: target });
          selected = target;
          if (call?.cef) return respond({});
        }
      }
      if (method === 'Target.createTarget') {
        if (call?.cef) {
          const result = await call.request('create', { url: params.url || 'about:blank' });
          selected = result.targetId;
          handles.clear();
          return respond(result);
        }
        creates.add(id);
      }
      if (method === 'Target.closeTarget' && call?.cef) return respond(await call.request('close', { id: target }));
      if (up.readyState === WebSocket.OPEN) up.send(raw.toString());
    } catch (error) {
      down.send(JSON.stringify({ id, sessionId, error: { code: -32000, message: error.message } }));
    }
  });
});
bridge.listen(0, '127.0.0.1');
await once(bridge, 'listening');
const address = '127.0.0.1:' + bridge.address().port;
args[1] = 'http://' + address;
const win = process.platform === 'win32';
const child = spawn(local || (win ? 'cmd' : 'npx'), local ? args : [...(win ? ['/c', 'npx'] : []), '-y', pkg, ...args],
  { stdio: ['pipe', 'pipe', 'inherit'] });
const send = msg => child.stdin.write(JSON.stringify(msg) + '\n');
const output = msg => process.stdout.write(JSON.stringify(msg) + '\n');
const pending = new Map();
let seq = 0;
const tool = (name, args) => {
  const id = 'panel-' + ++seq;
  const p = Promise.withResolvers();
  pending.set(id, p);
  send({ jsonrpc: '2.0', id, method: 'tools/call', params: { name, arguments: args } });
  return p.promise;
};
createInterface({ input: child.stdout }).on('line', line => {
  const msg = JSON.parse(line);
  const entry = !msg.method && pending.get(msg.id);
  if (!entry) return output(msg);
  pending.delete(msg.id);
  entry.resolve(msg);
});

async function begin() {
  const socket = new WebSocket(control, { origin });
  const start = Promise.withResolvers();
  const requests = new Map();
  socket.on('error', e => start.reject(e));
  socket.on('close', () => {
    const err = Error('Browser call ended');
    start.reject(err);
    for (const p of requests.values()) p.reject(err);
  });
  socket.on('message', raw => {
    const m = JSON.parse(raw);
    if (!m.seq) return start.resolve(m);
    requests.get(m.seq)?.resolve(m.result);
    requests.delete(m.seq);
  });
  return { ...await start.promise, socket, request(op, params) {
    if (socket.readyState !== WebSocket.OPEN) throw Error('Browser call ended');
    const p = Promise.withResolvers();
    const id = ++seq;
    requests.set(id, p);
    socket.send(JSON.stringify({ op, seq: id, ...params }));
    return p.promise;
  } };
}

// Intercept bringToFront during discovery. Neither the panel nor a page title changes while probing.
async function select(handle) {
  probe = {};
  try {
    const reply = playwright ? await tool('browser_tabs', { action: 'select', index: handle })
      : await tool('select_page', { pageId: handle, bringToFront: true });
    if (!probe.id || reply.error || reply.result?.isError) throw Error('Page selection expired. List the open pages again.');
    handles.set(handle, probe.id);
    return selected = probe.id;
  } finally {
    probe = undefined;
  }
}

async function align(target) {
  if (selected === target && selected) return;
  for (const [handle, id] of handles) {
    if (id === target && await select(handle) === target) return;
  }
  const list = playwright ? await tool('browser_tabs', { action: 'list' }) : await tool('list_pages', {});
  const text = list.result?.content?.map(c => c.text).join('\n') ?? '';
  const pattern = playwright ? /^- (\d+): /gm : /^(\d+): /gm;
  for (const match of text.matchAll(pattern)) {
    if (await select(Number(match[1])) === target) return;
  }
  throw Error('Page selection expired. List the open pages again.');
}

async function dispatch(msg) {
  const { name, arguments: args = {} } = msg.params;
  const listing = name === 'list_pages' || (name === 'browser_tabs' && args.action === 'list');
  const creating = name === 'new_page' || (name === 'browser_tabs' && args.action === 'new');
  const explicit = playwright ? (name === 'browser_tabs' && args.action === 'select' ? args.index : undefined) : args.pageId;
  try {
    call = await begin();
    if (!creating) {
      if (explicit !== undefined) await select(explicit);
      else await align(call.target);
      if (!call.tabs.includes(selected)) throw Error('The selected page closed.');
      if (!listing) await call.request('touch', { id: selected });
    }
    const p = Promise.withResolvers();
    pending.set(msg.id, p);
    send(msg);
    const reply = await p.promise;
    if (creating && selected && !reply.result?.isError) await call.request('touch', { id: selected });
    output(reply);
  } catch (error) {
    invalidate();
    output({ jsonrpc: '2.0', id: msg.id, result: { isError: true, content: [{ type: 'text', text: error.message }] } });
  } finally {
    call?.socket.close();
    call = undefined;
  }
}

let queue = Promise.resolve();
const input = createInterface({ input: process.stdin });
input.on('line', line => {
  const msg = JSON.parse(line);
  if (msg.method === 'tools/call') queue = queue.then(() => dispatch(msg));
  else send(msg);
});
function stop() {
  call?.socket.terminate();
  for (const ws of sockets.clients) ws.terminate();
  bridge.close();
  child.stdin.end();
  setTimeout(() => child.kill(), 1500).unref();
}
input.on('close', stop);
process.once('SIGTERM', stop);
child.on('exit', code => process.exit(code ?? 1));
