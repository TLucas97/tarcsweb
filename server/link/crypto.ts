import {
  createCipheriv,
  createDecipheriv,
  createHmac,
  hkdfSync,
  randomBytes,
  randomInt,
  timingSafeEqual,
} from 'node:crypto';
import { ristretto255 } from '@noble/curves/ed25519.js';
import { bytesToNumberLE } from '@noble/curves/abstract/utils.js';
import { sha512 } from '@noble/hashes/sha2.js';

export const CODE_ALPHABET = '23456789ABCDEFGHJKLMNPQRSTUVWXYZ';

export function newCode(): string {
  return Array.from({ length: 6 }, () => CODE_ALPHABET[randomInt(CODE_ALPHABET.length)]).join('');
}

export function normalizeCode(input: string): string | null {
  const stripped = input.replace(/[\s-]/g, '');
  if (!/^[A-Za-z2-9]{6}$/.test(stripped)) return null;
  const code = stripped.toUpperCase();
  return [...code].every(char => CODE_ALPHABET.includes(char)) ? code : null;
}

export function formatCode(code: string): string {
  return `${code.slice(0, 3)}-${code.slice(3)}`;
}

export function inviteRoom(code: string): string {
  return code.slice(0, 3);
}

export type Role = 'host' | 'guest';
export type Channel = { seal(msg: unknown): string; open(data: string): unknown | null };
export type Handshake = {
  myConfirm: string;
  checkConfirm(peerMac: string): boolean;
  sas: string[];
  room: string;
  channel(): Channel;
};
export type Pake = { y: string; finish(peerY: string): Handshake | null };

export const SAS_EMOJIS: readonly string[] = Object.freeze([
  '🐶', '🐱', '🐭', '🐰', '🦊', '🐻', '🐼', '🐨',
  '🐯', '🦁', '🐮', '🐷', '🐸', '🐵', '🐔', '🐧',
  '🦉', '🦆', '🦋', '🐝', '🐢', '🐙', '🐬', '🦈',
  '🍎', '🍌', '🍇', '🍉', '🍓', '🍍', '🥝', '🥕',
  '🌽', '🍄', '🍞', '🧀', '🍔', '🍕', '🍩', '🎂',
  '🔑', '🔒', '🔔', '🎈', '🎁', '🎸', '🎺', '🥁',
  '🚗', '🚲', '🚀', '🚁', '🚂', '⛵', '⚓', '⛽',
  '🌵', '🌻', '🌴', '🌈', '🔥', '🌙', '⭐', '💎',
]);

const Point = ristretto255.Point;
const EMPTY_SALT = Buffer.alloc(0);
const COUNTER_BYTES = 8;
const TAG_BYTES = 16;
type Direction = 'h2g' | 'g2h';

function derive(key: Uint8Array, info: string, length = 32, salt = EMPTY_SALT): Buffer {
  return Buffer.from(hkdfSync('sha256', key, salt, info, length));
}

function decodeBase64url(value: string): Buffer | null {
  if (typeof value !== 'string') return null;
  const bytes = Buffer.from(value, 'base64url');
  return bytes.toString('base64url') === value ? bytes : null;
}

function makeChannel(isk: Buffer, send: Direction, receive: Direction): Channel {
  const sendKey = derive(isk, send);
  const receiveKey = derive(isk, receive);
  const sendTag = Buffer.from(`${send}\0`, 'ascii');
  const receiveTag = Buffer.from(`${receive}\0`, 'ascii');
  let sendCounter = 0n;
  let lastReceived = -1n;

  // Base64url frame: 8-byte big-endian counter || ciphertext || 16-byte tag.
  return {
    seal(msg) {
      const plaintext = JSON.stringify(msg);
      if (plaintext === undefined) throw new TypeError('Link message must be JSON-serializable');
      const counter = Buffer.alloc(COUNTER_BYTES);
      counter.writeBigUInt64BE(sendCounter);
      sendCounter += 1n;
      const nonce = Buffer.concat([sendTag, counter]);
      const cipher = createCipheriv('chacha20-poly1305', sendKey, nonce, { authTagLength: TAG_BYTES });
      const ciphertext = Buffer.concat([cipher.update(plaintext, 'utf8'), cipher.final()]);
      return Buffer.concat([counter, ciphertext, cipher.getAuthTag()]).toString('base64url');
    },
    open(data) {
      const frame = decodeBase64url(data);
      if (!frame || frame.length <= COUNTER_BYTES + TAG_BYTES) return null;
      const counter = frame.readBigUInt64BE();
      if (counter <= lastReceived) return null;

      try {
        const nonce = Buffer.concat([receiveTag, frame.subarray(0, COUNTER_BYTES)]);
        const decipher = createDecipheriv('chacha20-poly1305', receiveKey, nonce, { authTagLength: TAG_BYTES });
        decipher.setAuthTag(frame.subarray(-TAG_BYTES));
        const plaintext = Buffer.concat([decipher.update(frame.subarray(COUNTER_BYTES, -TAG_BYTES)), decipher.final()]);
        const message: unknown = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(plaintext));
        lastReceived = counter;
        return message;
      } catch {
        return null;
      }
    },
  };
}

export function startPake(code: string, role: Role): Pake {
  const normalized = normalizeCode(code);
  if (normalized === null) throw new TypeError('Invalid link code');

  // This map consumes the SHA-512 digest directly, with no second hash.
  const generator = Point.hashToCurve(sha512(Buffer.from(`tarcsweb-link-v1|${normalized}`)));
  let scalar: bigint;
  do {
    scalar = Point.Fn.create(bytesToNumberLE(randomBytes(64)));
  } while (scalar === 0n);

  const myBytes = Buffer.from(generator.multiply(scalar).toBytes());
  const isHost = role === 'host';
  const peerRole = isHost ? 'guest' : 'host';
  return {
    y: myBytes.toString('base64url'),
    finish(peerY) {
      const peerBytes = decodeBase64url(peerY);
      if (peerBytes?.length !== 32) return null;
      let peerPoint: InstanceType<typeof Point>;
      try {
        peerPoint = Point.fromBytes(peerBytes);
      } catch {
        return null;
      }
      if (peerPoint.is0()) return null;

      const transcript = Buffer.concat(isHost ? [myBytes, peerBytes] : [peerBytes, myBytes]);
      const sharedPoint = peerPoint.multiply(scalar);
      const isk = derive(sharedPoint.toBytes(), 'tw-link isk', 32, transcript);
      const confirmKey = derive(isk, 'confirm');
      const myMac = createHmac('sha256', confirmKey).update(role).update(transcript).digest('base64url');
      const peerMac = createHmac('sha256', confirmKey).update(peerRole).update(transcript).digest();
      let channel: Channel | undefined;
      return {
        myConfirm: myMac,
        checkConfirm(value) {
          const receivedMac = decodeBase64url(value);
          return receivedMac?.length === peerMac.length && timingSafeEqual(receivedMac, peerMac);
        },
        sas: Array.from(derive(isk, 'sas', 4), byte => SAS_EMOJIS[byte % 64]),
        room: derive(isk, 'room', 16).toString('hex'),
        channel() {
          return channel ??= makeChannel(isk, isHost ? 'h2g' : 'g2h', isHost ? 'g2h' : 'h2g');
        },
      };
    },
  };
}
