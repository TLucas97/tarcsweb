# Session link relay

## Run locally

From `app/`, run:

```sh
node relay/node/relay.ts
```

The relay listens on `127.0.0.1:8790` by default. Set `HOST` or `PORT` to change the address. Enter the relay's WebSocket URL in **Settings → Link relay**.

## Host your relay

From `app/`, run:

```sh
cd relay/worker && npx wrangler login && npx wrangler deploy
```

Paste the printed URL into **Settings → Link relay** with the `wss://` scheme. Copy the invite and have the guest paste it into **Join**.

## Reconnecting to a room

Invite rooms with IDs shorter than 32 characters reject a second connection for the same role with `err: busy` and close code `4409`.

In post-handshake rooms with IDs of 32 characters or more, the newest connection takes the role. The relay closes the previous socket with code `4001` and reason `replaced` without sending an error frame. The other peer stays connected and receives `{"t":"peer","on":true}` again without a `peer off` in between.
