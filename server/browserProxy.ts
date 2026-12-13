import { Server } from '@modelcontextprotocol/sdk/server/index.js';
import { Client } from '@modelcontextprotocol/sdk/client/index.js';
import { StdioClientTransport } from '@modelcontextprotocol/sdk/client/stdio.js';
import { CallToolRequestSchema, ErrorCode, ListToolsRequestSchema, McpError, type CallToolRequestParams } from '@modelcontextprotocol/sdk/types.js';
import type { McpServerConfig } from '@anthropic-ai/claude-agent-sdk';
import { randomUUID } from 'node:crypto';

// Codex has no SDK PreToolUse hook; its browser packs wait at the MCP boundary instead.
export function browserProxy(config: McpServerConfig, before: (signal: AbortSignal, id: string, call: CallToolRequestParams) => Promise<void>, after: (id: string) => void) {
  const server = new Server({ name: 'session-browser', version: '1.0.0' }, { capabilities: { tools: {} } });
  // One client per pack process: a pack that failed to start or exited drops its client, so the next call starts a new one.
  let connected: Promise<Client> | null = null;
  // Only the connection a call used: a late timeout must not close a pack another call already restarted.
  const drop = (which = connected) => {
    if (connected === which) connected = null;
    void which?.then((c) => c.close(), () => {});
  };
  const connect = () => {
    if (!('command' in config)) throw new Error('Browser packs require a local stdio server.');
    if (connected) return connected;
    const client = new Client({ name: 'session-browser', version: '1.0.0' });
    const ready: Promise<Client> = client.connect(new StdioClientTransport({ command: config.command, args: config.args, env: config.env, stderr: 'inherit' }))
      .then(() => client, (error) => {
        if (connected === ready) connected = null;
        throw error;
      });
    client.onclose = () => {
      if (connected === ready) connected = null;
    };
    return connected = ready;
  };
  server.setRequestHandler(ListToolsRequestSchema, async (request) => (await connect()).listTools(request.params));
  server.setRequestHandler(CallToolRequestSchema, async (request, extra) => {
    const id = randomUUID();
    let used: Promise<Client> | null = null;
    try {
      await before(extra.signal, id, request.params);
      used = connect();
      const client = await used;
      return await client.callTool(request.params, undefined, { signal: extra.signal, timeout: ('timeout' in config && config.timeout) || 120_000 });
    } catch (error) {
      // The pack keeps waiting on the hung page after we give up; drop it now so the next call starts a fresh one.
      if (error instanceof McpError && error.code === ErrorCode.RequestTimeout) drop(used);
      return { isError: true, content: [{ type: 'text', text: error instanceof Error ? error.message : String(error) }] };
    } finally {
      after(id);
    }
  });
  server.onclose = () => drop();
  return server;
}
