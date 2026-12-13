import type { CanUseTool, PermissionResult } from '@anthropic-ai/claude-agent-sdk';
import type { Mode, ServerEvent } from '../protocol.ts';
import { summarizeFor, verbOf } from '../tools.ts';
import { oneLine } from '../text.ts';
import { after, before, plainReadOnly } from './gate.ts';
import { GUEST_API, GUEST_API_PT, runScript } from './sandbox.ts';
import { say } from '../modelText.ts';
import { tr } from '../i18n.ts';
import { accountEnv, nestedClaude, outsideAccountPath } from '../claudeAccounts.ts';
import { basename } from 'node:path';
import { execute, normalize, SHELL } from './tools.ts';
import type { GateContext, InnerCall, InnerData, InnerTool, RunLimits } from './types.ts';
import type { CodeCommand, CodeExit } from '../agents.ts';
import { INNER_TOOLS } from './types.ts';

export const CODE_TOOL_NAME = 'code';

// Fixed per language, so the tool schema stays the same on every request of a CLI.
function platform() {
  if (!SHELL) return say('$ is unavailable here (no Git Bash found), so every $ call fails; use read(), grep() and glob(), and the Bash tool for commands.',
    '$ não está disponível aqui (Git Bash não encontrado), então toda chamada $ falha; use read(), grep() e glob(), e a ferramenta Bash para comandos.');
  const shell = basename(SHELL).replace(/\.exe$/i, '');
  const os = process.platform === 'darwin' ? say('macOS, BSD tools (stat -f %z, sed -i \'\', date -r; no GNU-only flags)', 'macOS, ferramentas BSD (stat -f %z, sed -i \'\', date -r; sem flags só do GNU)')
    : process.platform === 'win32' ? say('Windows through Git Bash (GNU tools, paths like /c/Users; no PowerShell or cmd)', 'Windows pelo Git Bash (ferramentas GNU, caminhos como /c/Users; sem PowerShell nem cmd)')
    : say('Linux, GNU tools', 'Linux, ferramentas GNU');
  return say(`$ runs in ${shell} on ${os}.${shell === 'zsh' ? ' In zsh an unmatched glob is an error, so quote globs or use find.' : ''}`,
    `$ roda em ${shell} no ${os}.${shell === 'zsh' ? ' No zsh, um glob sem correspondência é um erro, então ponha globs entre aspas ou use find.' : ''}`);
}

export const codeDescription = () => say(`Run a JavaScript program that calls shell, file and search tools, and get back only what it returns.
Use it instead of one tool call per step: chain commands, read several files, search and filter in one call, run independent calls with Promise.all, and return just the facts you need.
Each call inside the program goes through the user's hooks and permission rules like a normal tool call and may show the user a permission card; a denied or failed call throws, so catch it when the rest can go on.
The program is the body of an async function: use await and return. There is no require, import, fs, network or timers, and nothing persists between runs.
Limits: 30 s of the program's own CPU time, 10 min overall (permission waits included), 30k chars of returned value and logs together, 200 calls per program with 8 running at once.
Every call is a round trip and a row the user sees: do per-file or per-item work in one command (find … -exec cmd {} +, one git or rg call) or one grep()/glob(), never a loop of $ calls.
read() sees a file's first 5 MB, returns at most 2000 lines and cuts longer lines at 2000 chars, and a command keeps 30k chars of output; a cut adds a note to Logs. Filter big files in the shell (grep, head, jq) instead of parsing them whole.
${platform()}
Grep and Glob are off. In Bypass mode, Bash only runs background processes (run_in_background), so shell work goes here. In other modes, a shell command that would need the user's approval is refused inside the program with a message; run those with Bash, and use this tool to batch reads, searches and commands that need no approval. Edit files with Edit and Write, never from the shell (no sed -i, redirects or heredocs into files). Read images and PDFs with Read.

API:
${GUEST_API}`, `Roda um programa JavaScript que chama ferramentas de shell, arquivo e busca, e devolve só o que ele retorna.
Use em vez de uma chamada de ferramenta por passo: encadeie comandos, leia vários arquivos, busque e filtre em uma chamada só, rode chamadas independentes com Promise.all e retorne só os fatos de que precisa.
Cada chamada dentro do programa passa pelos hooks e regras de permissão do usuário, como uma chamada de ferramenta normal, e pode mostrar a ele um card de permissão; uma chamada negada ou que falhou lança um erro, então capture-o quando o resto puder continuar.
O programa é o corpo de uma função assíncrona: use await e return. Não há require, import, fs, rede nem timers, e nada persiste entre execuções.
Limites: 30 s de CPU do próprio programa, 10 min no total (incluindo esperas de permissão), 30 mil caracteres somando valor retornado e logs, 200 chamadas por programa, com 8 rodando ao mesmo tempo.
Cada chamada é uma ida e volta e uma linha que o usuário vê: faça o trabalho por arquivo ou por item em um comando (find … -exec cmd {} +, uma chamada git ou rg) ou em um grep()/glob(), nunca em um laço de chamadas $.
read() vê os primeiros 5 MB de um arquivo, devolve no máximo 2000 linhas e corta linhas maiores em 2000 caracteres, e um comando guarda 30 mil caracteres de saída; um corte acrescenta uma nota em Logs. Filtre arquivos grandes no shell (grep, head, jq) em vez de analisá-los inteiros.
${platform()}
Grep e Glob estão desligadas. No modo Bypass, Bash só roda processos em segundo plano (run_in_background), então o trabalho de shell vem para cá. Nos outros modos, um comando de shell que precisaria da aprovação do usuário é recusado dentro do programa com uma mensagem; rode esses com Bash e use esta ferramenta para agrupar leituras, buscas e comandos que não precisam de aprovação. Edite arquivos com Edit e Write, nunca pelo shell (sem sed -i, redirecionamentos ou heredocs para arquivos). Leia imagens e PDFs com Read.

API:
${GUEST_API_PT}`);

export type CodeArgs = { code: string; description?: string; timeout?: number };
export type CodeReply = { text: string; isError: boolean };
export type CodeBroker = (args: CodeArgs, callId: string | undefined, signal: AbortSignal | undefined) => Promise<CodeReply>;

export type CodeHost = {
  readOnly?: () => boolean;
  accountId: () => string;
  tabId: () => string;
  cwd: () => string;
  mode: () => Mode;
  hookRewrites: () => boolean;
  sessionId: () => string;
  transcriptPath: () => Promise<string>;
  push: (e: ServerEvent) => void;
  askTool: (tool: string, input: Record<string, unknown>, opts: Parameters<CanUseTool>[2]) => Promise<PermissionResult>;
  // Shell commands the turn waits on, so long ones show in Processes, where stop kills just that command.
  command?: (id: string, cmd: CodeCommand) => { output: (chunk: string) => void; end: (r: CodeExit) => void };
};

const CPU_MS = 30_000;
const WALL_MS = 600_000;
const MEMORY = 256 * 1024 * 1024;
const OUTPUT_CHARS = 30_000;
// A runaway loop of calls would flood the conversation with rows and permission cards.
const CALLS_MAX = 200;

const isInner = (t: string): t is InnerTool => (INNER_TOOLS as string[]).includes(t);

function failure(tool: InnerTool, data: InnerData) {
  const text = 'stderr' in data ? data.stderr : 'output' in data ? data.output : 'text' in data ? data.text : 'files' in data ? data.files[0] : '';
  return text || say(`${tool} failed`, `${tool} falhou`);
}

// One mcp__app__code call: the program runs in the sandbox; each inner call is gated, run and shown as its own row.
export function codeBroker(host: CodeHost): CodeBroker {
  return async ({ code, timeout, description }, callId, outer) => {
    const readOnly = host.readOnly?.();
    const ctl = new AbortController();
    const stop = () => ctl.abort();
    if (outer?.aborted) return { text: say('The program was stopped before it started.', 'O programa foi parado antes de começar.'), isError: true };
    outer?.addEventListener('abort', stop, { once: true });
    const base = callId ?? `code-${Date.now().toString(36)}`;
    const notes: string[] = [];
    let n = 0;
    const transcript = await host.transcriptPath();
    // Open cards, so a run that times out says it was waiting on the user, not on the program.
    const waiting = new Map<string, string>();
    const ctx: GateContext = {
      accountId: host.accountId(),
      cwd: host.cwd(), mode: host.mode(), sessionId: host.sessionId(), transcriptPath: transcript, signal: ctl.signal, hookRewrites: host.hookRewrites(),
      ask: async (call, why) => {
        // Outside Bypass, a shell command that needs approval goes to Bash, where the CLI's own checks decide.
        const mode = host.mode();
        if (call.tool === 'Bash' && mode !== 'bypassPermissions') {
          return { allow: false, message: say(`In ${mode} mode this command needs approval; run it with the Bash tool instead of inside the code tool.`, `No modo ${mode}, este comando precisa de aprovação; rode-o com a ferramenta Bash, não dentro da ferramenta code.`) };
        }
        waiting.set(call.id, `${call.tool} ${summarizeFor(ctx.cwd, call.tool, call.input)}`);
        try {
          const r = await host.askTool(call.tool, call.input, { signal: ctl.signal, toolUseID: call.id, title: why ? `Code · ${why}` : 'Code' } as Parameters<CanUseTool>[2]);
          return r.behavior === 'allow' ? { allow: true, input: (r.updatedInput as Record<string, unknown> | undefined) ?? call.input } : { allow: false, message: r.message };
        } finally {
          waiting.delete(call.id);
        }
      },
    };
    const call = async (tool: InnerTool, args: Record<string, unknown>): Promise<InnerData> => {
      if (!isInner(tool)) throw new Error(say(`Unknown tool ${String(tool)}`, `Ferramenta desconhecida: ${String(tool)}`));
      if (++n > CALLS_MAX) {
        throw new Error(say(`A program may make at most ${CALLS_MAX} tool calls, so it stopped and returned nothing. Do per-item work in one command (find … -exec cmd {} +, xargs) or one grep()/glob() call.`,
          `Um programa pode fazer no máximo ${CALLS_MAX} chamadas de ferramenta, então ele parou e não retornou nada. Faça o trabalho por item em um comando (find … -exec cmd {} +, xargs) ou em uma chamada grep()/glob().`));
      }
      const first = normalize({ id: `${base}:${n}`, tool, input: args }, ctx.cwd);
      const row = (c: InnerCall) => ({ type: 'tool' as const, id: c.id, name: c.tool, verb: verbOf(c.tool), summary: summarizeFor(ctx.cwd, c.tool, c.input), parent: base });
      // The row waits for the decision so it shows the input that runs (a hook may rewrite it); a card holds its place meanwhile.
      // A mode switch during the decision decides again under the new mode.
      let decision;
      for (let tries = 0; ; tries++) {
        const mode = host.mode();
        decision = await before(first, { ...ctx, mode });
        if (host.mode() === mode || tries >= 2) break;
      }
      if (ctl.signal.aborted) throw new Error(say('The program was stopped.', 'O programa foi parado.'));
      notes.push(...decision.context);
      if (!decision.allow) {
        host.push(row(first));
        host.push({ type: 'tool-result', id: first.id, error: oneLine(decision.message, 300), parent: base });
        throw new Error(decision.message);
      }
      const ran = normalize({ ...first, input: decision.input }, ctx.cwd);
      // Check the command after any hook rewrites, even in bypass mode.
      if (readOnly && ran.tool === 'Bash' && (typeof ran.input.command !== 'string'
        || !await plainReadOnly(ran.input.command, ctx.cwd, ctx.accountId).catch(() => false))) {
        throw new Error(say('Only local reads are allowed this turn.', 'Neste turno só são permitidas leituras locais.'));
      }
      if (ran.tool === 'Bash' && host.accountId() !== 'main' && nestedClaude(ran.input.command)) throw new Error(tr('Start Claude from this account’s session instead of the terminal.'));
      const outside = await outsideAccountPath(host.accountId(), ctx.cwd, ctx.cwd, ran.tool, ran.input, host.tabId(), host.sessionId());
      if (outside) {
        const permission = await host.askTool(ran.tool, ran.input, { signal: ctl.signal, requestId: ran.id, toolUseID: ran.id, title: tr('Outside account folders: {path}', { path: outside }) });
        if (permission.behavior === 'deny') throw new Error(permission.message);
      }
      host.push(row(ran));
      // A shell command gets its own stop, so the Processes panel can end it while the program goes on.
      const own = ran.tool === 'Bash' ? new AbortController() : null;
      const track = own && host.command?.(ran.id, {
        command: String(ran.input.command ?? ''), cwd: ctx.cwd, callId,
        label: (typeof ran.input.description === 'string' && ran.input.description) || description || null,
        stop: () => own.abort(),
      });
      const signal = own ? AbortSignal.any([ctl.signal, own.signal]) : ctl.signal;
      const out = await execute(ran, ctx.cwd, signal, decision.searchPathAllowed, accountEnv(host.accountId()), track?.output);
      if (track && 'exitCode' in out.data) {
        track.end({ exit: out.data.exitCode, interrupted: out.data.interrupted, ...(out.isError && !out.data.interrupted && out.data.stderr ? { error: out.data.stderr } : {}) });
      }
      if (own?.signal.aborted && !ctl.signal.aborted) {
        host.push({ type: 'tool-result', id: ran.id, error: tr('Stopped'), parent: base });
        throw new Error(say('The user stopped this command from the Processes panel.', 'O usuário parou este comando pelo painel Processos.'));
      }
      const skipped = decision.searchNote?.();
      if (skipped) notes.push(skipped);
      const post = await after(ran, ran.input, out, ctx);
      notes.push(...post.context);
      // A plain non-zero exit goes back as data, so the guest's $ decides (it throws unless .nothrow()).
      const exited = 'exitCode' in out.data && out.data.exitCode > 0 && !out.data.interrupted;
      const why = exited && 'exitCode' in out.data ? `exit ${out.data.exitCode}${out.data.stderr ? `: ${out.data.stderr}` : ''}` : out.isError ? failure(tool, out.data) : null;
      if (ctl.signal.aborted) {
        host.push({ type: 'tool-result', id: ran.id, error: tr('Stopped'), parent: base });
        throw new Error(say('The program was stopped.', 'O programa foi parado.'));
      }
      host.push({ type: 'tool-result', id: ran.id, error: why ? oneLine(why, 300) : null, parent: base });
      if (out.isError && !exited) throw new Error(failure(tool, out.data));
      return out.data;
    };
    const limits: RunLimits = { cpuMs: CPU_MS, wallMs: Math.min(timeout ?? WALL_MS, WALL_MS), memoryBytes: MEMORY, maxOutputChars: OUTPUT_CHARS };
    try {
      const r = await runScript(code, call, limits, ctl.signal);
      const open = [...waiting.values()];
      const stuck = !r.ok && open.length ? `\n${say(`It was still waiting for the user's permission on: ${open.join('; ')}. The user may not have seen the card; say so instead of retrying the same call.`,
        `Ele ainda esperava a permissão do usuário em: ${open.join('; ')}. O usuário pode não ter visto o card; diga isso em vez de repetir a mesma chamada.`)}` : '';
      const parts = [r.ok ? `${say('Result', 'Resultado')}:\n${r.value || say('(no value returned)', '(nenhum valor retornado)')}` : `${say('Error', 'Erro')}: ${r.error}${stuck}`];
      if (r.logs.length) parts.push(`Logs:\n${r.logs.join('\n')}`);
      if (notes.length) parts.push(`${say('Hook notes', 'Notas dos hooks')}:\n${[...new Set(notes)].join('\n')}`);
      if (r.truncated) parts.push(say(`(Output cut at ${OUTPUT_CHARS} chars; return less.)`, `(Saída cortada em ${OUTPUT_CHARS} caracteres; retorne menos.)`));
      return { text: parts.join('\n\n'), isError: !r.ok };
    } finally {
      outer?.removeEventListener('abort', stop);
      ctl.abort();
    }
  };
}
