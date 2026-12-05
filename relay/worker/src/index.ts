/// <reference path="./workers.d.ts" />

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
} from "../../protocol.ts";

interface Env {
  ROOMS: DurableObjectNamespace;
}

export default {
  fetch(request: Request, env: Env): Response | Promise<Response> {
    const url = new URL(request.url);
    if (request.method === "GET" && url.pathname === "/healthz") return new Response("ok");
    const name = roomName(url);
    if (!name) return new Response(null, { status: 404 });
    if (request.method !== "GET" || request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
      return new Response(null, { status: 400 });
    }
    return env.ROOMS.get(env.ROOMS.idFromName(name)).fetch(request);
  },
};

export class Room {
  private readonly state: DurableObjectState;
  private readonly frames = new WeakMap<WebSocket, number[]>();
  private readonly encoder = new TextEncoder();

  constructor(state: DurableObjectState) {
    this.state = state;
  }

  fetch(request: Request): Response {
    const url = new URL(request.url);
    const name = roomName(url);
    const role = roomRole(url);
    if (!name || !role) return new Response(null, { status: 400 });

    const { 0: client, 1: server } = new WebSocketPair();
    const upgrade = new Response(null, { status: 101, webSocket: client });
    const replace = allowsRoleReplacement(name);
    const occupants = this.state.getWebSockets(role);
    if (!replace && occupants.some((socket) => socket.readyState !== WebSocket.CLOSED)) {
      this.state.acceptWebSocket(server);
      this.reject(server, "busy");
      return upgrade;
    }

    this.state.acceptWebSocket(server, [role]);
    if (replace) {
      const previous = occupants.find((socket) => socket.deserializeAttachment() !== true);
      if (previous) {
        // The replaced socket's departure may arrive after the new socket leaves.
        previous.serializeAttachment(true);
        this.frames.delete(previous);
        if (previous.readyState === WebSocket.OPEN) previous.close(REPLACED_CLOSE_CODE, "replaced");
      }
    }
    const peer = this.openSocket(otherRole(role));
    server.send(peerFrame(peer !== undefined));
    peer?.send(peerFrame(true));
    return upgrade;
  }

  webSocketMessage(socket: WebSocket, message: string | ArrayBuffer): void {
    const role = this.role(socket);
    if (!role || socket.readyState !== WebSocket.OPEN) return;
    const size = typeof message === "string" ? this.encoder.encode(message).byteLength : message.byteLength;
    if (size > MAX_FRAME_BYTES) return this.reject(socket, "size");

    const frames = this.frames.get(socket) ?? [];
    this.frames.set(socket, frames);
    if (!allowFrame(frames)) return this.reject(socket, "rate");
    if (typeof message !== "string" || !isDataFrame(message)) return this.reject(socket, "bad");
    this.openSocket(otherRole(role))?.send(message);
  }

  webSocketClose(socket: WebSocket): void {
    const role = this.role(socket);
    if (!role || socket.deserializeAttachment() === true) return;
    // An error and a close can refer to the same departure.
    socket.serializeAttachment(true);
    this.frames.delete(socket);
    if (!this.openSocket(role)) this.openSocket(otherRole(role))?.send(peerFrame(false));
  }

  webSocketError(socket: WebSocket): void {
    if (socket.readyState === WebSocket.OPEN) socket.close(1011);
    this.webSocketClose(socket);
  }

  private role(socket: WebSocket): Role | undefined {
    const [tag] = this.state.getTags(socket);
    if (tag === "host" || tag === "guest") return tag;
  }

  private openSocket(role: Role): WebSocket | undefined {
    return this.state.getWebSockets(role).find((socket) => socket.readyState === WebSocket.OPEN);
  }

  private reject(socket: WebSocket, code: RelayError): void {
    socket.send(errorFrame(code));
    socket.close(closeCodes[code]);
  }
}
