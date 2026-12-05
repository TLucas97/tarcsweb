import { createServer } from "node:http";
import { WebSocket, WebSocketServer } from "ws";
import {
  MAX_FRAME_BYTES,
  REPLACED_CLOSE_CODE,
  allowFrame,
  allowsRoleReplacement,
  closeCodes,
  errorFrame,
  isDataFrame,
  otherRole,
  peerFrame,
  roomName,
  roomRole,
  type RelayError,
  type Role,
} from "../protocol.ts";

class RelaySocket extends WebSocket {
  alive = true;
  readonly frames: number[] = [];

  override close(code?: number, reason?: string | Buffer): void {
    // ws calls close(code) on receiver errors and close(code, reason) on peer closes.
    if (this.readyState === WebSocket.OPEN && reason === undefined) {
      if (code === 1009) return this.reject("size");
      if (code === 1002 || code === 1007 || code === 1008) return this.reject("bad");
    }
    super.close(code, reason);
  }

  reject(code: RelayError): void {
    this.send(errorFrame(code));
    super.close(closeCodes[code]);
  }
}

const host = process.env.HOST ?? "127.0.0.1";
const port = Number(process.env.PORT ?? 8790);
const rooms = new Map<string, Partial<Record<Role, RelaySocket>>>();
const wss = new WebSocketServer({
  noServer: true,
  WebSocket: RelaySocket,
  maxPayload: MAX_FRAME_BYTES,
});

const server = createServer((request, response) => {
  if (request.method === "GET" && request.url === "/healthz") {
    response.writeHead(200, { "Content-Type": "text/plain" }).end("ok");
    return;
  }
  response.writeHead(404).end();
});

server.on("upgrade", (request, connection, head) => {
  const url = request.url?.startsWith("/") ? new URL(`http://localhost${request.url}`) : undefined;
  const name = url && roomName(url);
  const role = url && roomRole(url);
  if (request.method !== "GET" || !name || !role) {
    connection.end("HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
    return;
  }

  wss.handleUpgrade(request, connection, head, (socket) => {
    socket.on("error", () => {
      if (socket.readyState === WebSocket.OPEN) socket.terminate();
    });

    const room = rooms.get(name) ?? {};
    const previous = room[role];
    if (previous && !allowsRoleReplacement(name)) return socket.reject("busy");

    const peerRole = otherRole(role);
    room[role] = socket;
    rooms.set(name, room);
    previous?.close(REPLACED_CLOSE_CODE, "replaced");

    socket.on("pong", () => { socket.alive = true; });
    socket.on("close", () => {
      if (room[role] !== socket) return;
      delete room[role];
      const peer = room[peerRole];
      if (!peer) rooms.delete(name);
      else if (peer.readyState === WebSocket.OPEN) peer.send(peerFrame(false));
    });
    socket.on("message", (raw, isBinary) => {
      if (socket.readyState !== WebSocket.OPEN) return;
      if (!allowFrame(socket.frames)) return socket.reject("rate");
      if (isBinary) return socket.reject("bad");
      const message = raw.toString();
      if (!isDataFrame(message)) return socket.reject("bad");
      const peer = room[peerRole];
      if (peer?.readyState === WebSocket.OPEN) peer.send(message);
    });

    const peer = room[peerRole];
    const peerOn = peer?.readyState === WebSocket.OPEN;
    socket.send(peerFrame(peerOn));
    if (peerOn) peer.send(peerFrame(true));
  });
});

const keepalive = setInterval(() => {
  for (const socket of wss.clients) {
    if (socket.readyState !== WebSocket.OPEN) continue;
    if (!socket.alive) {
      socket.terminate();
      continue;
    }
    socket.alive = false;
    socket.ping();
  }
}, 30_000);
keepalive.unref();

server.listen(port, host, () => console.log(`Relay listening on ${host}:${port}`));
