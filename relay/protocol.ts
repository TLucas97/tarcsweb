export type Role = "host" | "guest";

export const MAX_FRAME_BYTES = 64 * 1024;
export const REPLACED_CLOSE_CODE = 4001;
const MAX_FRAMES_PER_MINUTE = 120;
const MINUTE_MS = 60_000;

export const closeCodes = {
  busy: 4409,
  size: 1009,
  rate: 4429,
  bad: 4400,
};

export type RelayError = keyof typeof closeCodes;

export function roomName(url: URL): string | undefined {
  return /^\/v1\/room\/([A-Za-z0-9_-]{3,64})$/.exec(url.pathname)?.[1];
}

export function allowsRoleReplacement(name: string): boolean {
  return name.length >= 32;
}

export function roomRole(url: URL): Role | undefined {
  const roles = url.searchParams.getAll("role");
  const role = roles[0];
  if (roles.length === 1 && (role === "host" || role === "guest")) return role;
}

export function otherRole(role: Role): Role {
  return role === "host" ? "guest" : "host";
}

export function peerFrame(on: boolean): string {
  return JSON.stringify({ t: "peer", on });
}

export function errorFrame(code: RelayError): string {
  return JSON.stringify({ t: "err", code });
}

export function allowFrame(timestamps: number[]): boolean {
  const now = performance.now();
  if (timestamps.length === MAX_FRAMES_PER_MINUTE) {
    if (now - timestamps[0] < MINUTE_MS) return false;
    timestamps.shift();
  }
  timestamps.push(now);
  return true;
}

export function isDataFrame(message: string): boolean {
  let frame: unknown;
  try {
    frame = JSON.parse(message);
  } catch {
    return false;
  }
  return typeof frame === "object" && frame !== null
    && "t" in frame && frame.t === "data"
    && "d" in frame && typeof frame.d === "string" && /^[A-Za-z0-9_-]+$/.test(frame.d)
    && Object.keys(frame).length === 2;
}
