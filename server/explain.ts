import { spawn } from 'node:child_process';
import { mkdir, rm, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { accountEnv } from './claudeAccounts.ts';
import { query } from '@anthropic-ai/claude-agent-sdk';
import type { ExplainEvent, ExplainTurn } from './protocol.ts';
import { CACHE_DIR, config } from './config.ts';
import { tr } from './i18n.ts';
import { say } from './modelText.ts';

export const MAX_EXCERPT = 4000;
const MAX_TURNS_IN_PROMPT = 10;
const DRAWINGS = process.env.XDG_RUNTIME_DIR ? join(process.env.XDG_RUNTIME_DIR, 'tarcsweb-explain') : join(CACHE_DIR, 'explain');
const SVG_FENCE = /```svg\n([\s\S]*?)```/;
const REVIEW_MS = 180_000;

// English prompts verbatim from the explica mod; the pt-BR ones are faithful translations.
const reviewerPrompt = () => say(REVIEWER_EN, REVIEWER_PT);
const REVIEWER_EN = [
  'You review one diagram that explains a technical point to a layperson. You get the rendered PNG and its SVG source.',
  'Read the PNG first and look at it as the reader will. Then read the SVG.',
  'Check: text cut off or overlapping, labels not on the shape they name, arrows that do not touch what they connect, parts too small to read, a canvas with large empty areas, and anything that reads as decoration instead of meaning.',
  'If the drawing is fine, reply with exactly: OK',
  'Otherwise reply with the full corrected SVG inside a ```svg code fence and nothing else. Keep the same viewBox, the same content and the same meaning; fix only what you saw. Same rules as the source: static SVG, no CSS, no foreignObject, no images, no external fonts, sans-serif, font-size 22 or larger.',
].join('\n');

const REVIEWER_PT = [
  'Você revisa um diagrama que explica um ponto técnico a um leigo. Você recebe o PNG renderizado e o SVG de origem.',
  'Leia o PNG primeiro e olhe para ele como o leitor vai olhar. Depois leia o SVG.',
  'Verifique: texto cortado ou sobreposto, rótulos fora da forma que nomeiam, setas que não tocam o que conectam, partes pequenas demais para ler, uma tela com grandes áreas vazias e qualquer coisa que pareça enfeite em vez de significado.',
  'Se o desenho estiver bom, responda exatamente: OK',
  'Caso contrário, responda com o SVG corrigido inteiro dentro de uma cerca de código ```svg e nada mais. Mantenha o mesmo viewBox, o mesmo conteúdo e o mesmo significado; corrija só o que você viu. As mesmas regras da origem: SVG estático, sem CSS, sem foreignObject, sem imagens, sem fontes externas, sans-serif, font-size 22 ou maior.',
].join('\n');

const RULES_EN = [
  `Answer in English, to someone with zero background who must truly get it. Your only job here is to make this one point understood.`,
  'Use the simplest words possible. Very short sentences, one idea each. No jargon: if a technical term is unavoidable, say what it is in plain words first.',
  'The first sentence states what the point means, in plain words. Everything after it adds detail in decreasing importance, so a reader who stops early still has the point.',
  'Explain exactly how the thing works, so the reader can picture it happening: name who or what takes part, then what happens first and what happens next, as "X does Y to Z". Describe the real mechanism, not a metaphor for it.',
  'Cut everything that does not serve that one point: no intro, no recap, no side facts.',
  'An everyday comparison is optional, at most one. Use it only when it maps closely onto the mechanism and makes it click faster than the direct explanation. When you use one, say which part of it is which part of the real thing, and say where it stops matching. When none fits well, use none.',
  'The default is no drawing: most answers are words only. A drawing costs the reader time, so it must earn its place.',
  'Add one only when both hold: the point is a structure or a flow among 3 to 5 parts, a before and after, or a screen layout; and a reader would still be lost after the words alone. Never for a definition, a single fact, a yes or no, or a point two sentences already settle. When in doubt, no drawing.',
  'In a drawing, labels sit on the shapes they name, connected parts sit next to each other, and each arrow carries a verb. The text must not repeat what the drawing already shows.',
  'When the point is about a UI or a screen, the drawing is a small wireframe of the layout: boxes for the regions, a short label saying what goes in each.',
  'A drawing is one standalone SVG inside a ```svg code fence, after the text.',
  'Make the drawing as detailed as the idea needs, and no more: every shape and label must carry meaning. Show the real parts, their order (number the arrows when order matters), what moves between them and, when useful, a before and after side by side. No decoration.',
  'SVG rules: <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 H" width="640" height="H"> with H between 360 and 640, chosen to fit the content without empty areas. White background, dark text, soft fills (2-5 colors) to tell regions apart.',
  'Allowed: g, defs, marker (for arrow heads), rect (rx for rounded corners), circle, ellipse, line, polyline, polygon, path, text, tspan. No CSS, no foreignObject, no images, no external fonts. font-family sans-serif, font-size 22 or larger, stroke-width 2 or 3.',
  'At most 16 shapes and 12 short labels in English. Keep every label inside the canvas, inside or beside its shape, and never overlapping. Leave room between parts. Escape & as &amp;.',
  'At most 130 words outside the drawing. No preamble, no closing offer, do not continue the task.',
];
const RULES_PT = [
  'Responda em português do Brasil, para alguém sem nenhuma base que precisa entender de verdade. O seu único trabalho aqui é fazer este ponto ser entendido.',
  'Use as palavras mais simples possíveis. Frases muito curtas, uma ideia em cada. Sem jargão: se um termo técnico for inevitável, diga antes, em palavras simples, o que ele é.',
  'A primeira frase diz o que o ponto significa, em palavras simples. Tudo o que vem depois acrescenta detalhe em ordem decrescente de importância, para quem parar antes ainda ficar com o ponto.',
  'Explique exatamente como a coisa funciona, para o leitor conseguir imaginá-la acontecendo: diga quem ou o que participa, depois o que acontece primeiro e o que acontece em seguida, na forma "X faz Y com Z". Descreva o mecanismo real, não uma metáfora dele.',
  'Corte tudo o que não serve a esse único ponto: sem introdução, sem recapitulação, sem fatos paralelos.',
  'Uma comparação com o dia a dia é opcional, no máximo uma. Use só quando ela corresponder de perto ao mecanismo e fizer a ficha cair mais rápido que a explicação direta. Ao usar uma, diga qual parte dela é qual parte da coisa real, e onde ela deixa de valer. Quando nenhuma servir bem, não use nenhuma.',
  'O padrão é não desenhar: a maioria das respostas é só texto. Um desenho custa tempo ao leitor, então precisa merecer o lugar.',
  'Acrescente um só quando as duas coisas valerem: o ponto é uma estrutura ou um fluxo entre 3 a 5 partes, um antes e depois ou o layout de uma tela; e o leitor ainda ficaria perdido só com as palavras. Nunca para uma definição, um fato único, um sim ou não, ou um ponto que duas frases já resolvem. Na dúvida, sem desenho.',
  'Em um desenho, os rótulos ficam sobre as formas que nomeiam, partes conectadas ficam lado a lado, e cada seta leva um verbo. O texto não pode repetir o que o desenho já mostra.',
  'Quando o ponto é sobre uma interface ou uma tela, o desenho é um pequeno wireframe do layout: caixas para as regiões, com um rótulo curto dizendo o que vai em cada uma.',
  'Um desenho é um SVG independente dentro de uma cerca de código ```svg, depois do texto.',
  'Faça o desenho tão detalhado quanto a ideia precisar, e não mais: cada forma e cada rótulo precisa ter significado. Mostre as partes reais, a ordem delas (numere as setas quando a ordem importar), o que passa de uma para a outra e, quando ajudar, um antes e depois lado a lado. Sem enfeites.',
  'Regras do SVG: <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 H" width="640" height="H"> com H entre 360 e 640, escolhido para caber o conteúdo sem áreas vazias. Fundo branco, texto escuro, preenchimentos suaves (2 a 5 cores) para distinguir as regiões.',
  'Permitidos: g, defs, marker (para pontas de seta), rect (rx para cantos arredondados), circle, ellipse, line, polyline, polygon, path, text, tspan. Sem CSS, sem foreignObject, sem imagens, sem fontes externas. font-family sans-serif, font-size 22 ou maior, stroke-width 2 ou 3.',
  'No máximo 16 formas e 12 rótulos curtos em português. Mantenha cada rótulo dentro da tela, dentro ou ao lado da sua forma, e nunca sobreposto. Deixe espaço entre as partes. Escape & como &amp;.',
  'No máximo 130 palavras fora do desenho. Sem preâmbulo, sem oferta no final, não continue a tarefa.',
];

function promptFor(excerpt: string, turns: readonly ExplainTurn[], question: string) {
  return config.agentLanguage === 'pt-BR' ? promptPt(excerpt, turns, question) : promptEn(excerpt, turns, question);
}

function promptPt(excerpt: string, turns: readonly ExplainTurn[], question: string) {
  const lines = [excerpt === ''
    ? 'O usuário abriu um painel lateral para que um ponto desta conversa seja explicado. Ele não selecionou nenhum trecho.'
    : 'O usuário selecionou o trecho abaixo desta conversa porque não o entendeu.', ...RULES_PT, ''];
  if (excerpt !== '') lines.push('<excerpt>', excerpt, '</excerpt>');
  if (turns.length > 0) {
    lines.push('', 'Esta é uma continuação no painel lateral. O que foi dito lá até agora:', '<side_conversation>');
    for (const turn of turns.slice(-MAX_TURNS_IN_PROMPT)) {
      if (turn.question !== '') lines.push(`Usuário: ${turn.question}`);
      lines.push(`Você: ${turn.text}`);
    }
    lines.push(
      '</side_conversation>',
      'Responda só à mensagem nova. Não repita o que o usuário já recebeu.',
      'Responda a uma pergunta direta de forma direta, em 1 a 3 frases simples.',
      'Em uma continuação, acrescente um desenho só quando o usuário claramente ainda estiver perdido e uma imagem nova mostraria o que as palavras não mostraram.',
      'Faça uma pergunta guia só quando a mensagem do usuário mostrar uma lacuna que você sabe nomear e ele já souber parte do assunto. Quem começa do zero recebe a explicação, não uma pergunta.',
      'Uma pergunta guia cobre um passo do que ele já sabe em direção ao ponto, e a resposta dela separa a leitura errada provável da leitura certa. Ofereça 2 ou 3 opções concretas quando puder ("A ou B?").',
      'Pergunte sobre o próprio assunto. Uma pergunta de comparação com o mundo real só vale quando encaixa bem.',
      'Uma pergunta por resposta, no máximo 40 palavras além da pergunta, e então pare e espere.',
      'Corrija um palpite errado em uma linha. Nunca repita uma pergunta que falhou: deixe-a mais estreita. Depois de duas respostas erradas ou "não sei", pare de perguntar e explique em duas frases.',
      'No máximo 3 rodadas de perguntas guia em um ponto.',
      'Nunca pergunte se ele entendeu. Para verificar, peça que ele diga com as próprias palavras ou aplique a um caso curto.',
      'Quando ele disser o ponto corretamente, confirme em uma frase em negrito e pare. Sem pergunta nova.',
    );
  }
  if (question === '') lines.push('', 'O usuário não fez pergunta: explique o trecho.');
  else lines.push('', 'O usuário diz exatamente o que não entendeu. Mire a resposta inteira nisso:', '<question>', question, '</question>');
  return lines.join('\n');
}

function promptEn(excerpt: string, turns: readonly ExplainTurn[], question: string) {
  const lines =
    excerpt === ''
      ? ['The user opened a side panel to get one point of this conversation explained. They selected no excerpt.']
      : ['The user selected the excerpt below from this conversation because they did not understand it.'];
  lines.push(...RULES_EN, '');
  if (excerpt !== '') lines.push('<excerpt>', excerpt, '</excerpt>');

  if (turns.length > 0) {
    lines.push(
      '',
      'This is a follow-up in the side panel. What was said there so far:',
      '<side_conversation>',
    );
    for (const turn of turns.slice(-MAX_TURNS_IN_PROMPT)) {
      if (turn.question !== '') lines.push(`User: ${turn.question}`);
      lines.push(`You: ${turn.text}`);
    }
    lines.push(
      '</side_conversation>',
      'Answer the new message only. Do not repeat what the user already got.',
      'Answer a direct question directly, in 1 to 3 plain sentences.',
      'In a follow-up, add a drawing only when the user is clearly still lost and a new picture would show what the words did not.',
      'Ask a guiding question only when the user message shows a gap you can name and they already know part of the topic. Someone starting from zero gets the explanation, not a question.',
      'A guiding question covers one step from what they already know toward the point, and its answer separates the likely misreading from the right reading. Offer 2 or 3 concrete options when you can ("A or B?").',
      'Ask about the topic itself. A real-world comparison question is fine only when it fits well.',
      'One question per reply, at most 40 words besides the question, then stop and wait.',
      `Correct a wrong guess in one line. Never repeat a question that failed: make it narrower. After two wrong or "I don't know" answers, stop asking and explain in two sentences.`,
      'At most 3 guiding rounds on one point.',
      'Never ask whether they understood. To check, ask them to say it in their own words, or to apply it to one short case.',
      'When they state the point correctly, confirm it in one bold sentence and stop. No new question.',
    );
  }

  if (question === '') {
    lines.push('', 'The user gave no question: explain the excerpt.');
  } else {
    lines.push('', 'The user says exactly what they did not get. Aim the whole answer at it:', '<question>', question, '</question>');
  }

  return lines.join('\n');
}

let warnedNoRsvg = false;

// rsvg-convert must accept the drawing, as in the mod; the PNG is what the reviewer looks at.
function rasterize(svg: string, file: string) {
  return writeFile(`${file}.svg`, svg).then(
    () => new Promise<boolean>((resolve) => {
      const child = spawn('rsvg-convert', ['-w', '960', '-b', 'white', `${file}.svg`, '-o', `${file}.png`], { stdio: 'ignore' });
      child.on('error', (err: NodeJS.ErrnoException) => {
        if (err.code === 'ENOENT' && !warnedNoRsvg) {
          warnedNoRsvg = true;
          console.warn('concept drawings are off: rsvg-convert is not installed (macOS: brew install librsvg; Debian/Ubuntu: librsvg2-bin; Arch/Fedora: librsvg)');
        }
        resolve(false);
      });
      child.on('close', (code) => resolve(code === 0));
    }),
    () => false,
  );
}

// The mod's reviewer subagent, as a one-shot Sonnet run that may only read the two files.
async function review(file: string, abort: AbortController, accountId: string): Promise<string | null> {
  const env: Record<string, string | undefined> = { ...accountEnv(accountId) };
  delete env.CLAUDE_CODE_PLUGIN_DIRS;
  const timer = setTimeout(() => abort.abort(), REVIEW_MS);
  const allowed = new Set([`${file}.png`, `${file}.svg`]);
  try {
    const q = query({
      prompt: say(`Rendered PNG: ${file}.png\nSVG source: ${file}.svg\nRead both and answer as instructed.`, `PNG renderizado: ${file}.png\nSVG de origem: ${file}.svg\nLeia os dois e responda como instruído.`),
      options: {
        ...(process.env.CW_CLAUDE_BIN ? { pathToClaudeCodeExecutable: process.env.CW_CLAUDE_BIN } : {}),
        model: 'sonnet', systemPrompt: reviewerPrompt(), tools: ['Read'], maxTurns: 4, settingSources: [], persistSession: false,
        strictMcpConfig: true, mcpServers: {}, cwd: DRAWINGS, env, abortController: abort, permissionMode: 'default',
        canUseTool: async (_name, input) =>
          allowed.has(String((input as { file_path?: unknown }).file_path))
            ? { behavior: 'allow', updatedInput: input }
            : { behavior: 'deny', message: say('Only the two drawing files may be read.', 'Só os dois arquivos do desenho podem ser lidos.') },
      },
    });
    for await (const m of q) if (m.type === 'result') return m.subtype === 'success' ? (SVG_FENCE.exec(m.result)?.[1] ?? null) : null;
    return null;
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}

const LIGHT_MODEL = 'claude-sonnet-5-5';
const LIGHT_MS = 90_000;

// The cheap path: Sonnet sees only the recent messages, with no settings, tools or CLAUDE.md to pay for.
export async function answerLight(recent: string, prompt: string, abort: AbortController, accountId = 'main'): Promise<string> {
  const env: Record<string, string | undefined> = { ...accountEnv(accountId) };
  delete env.CLAUDE_CODE_PLUGIN_DIRS;
  const timer = setTimeout(() => abort.abort(), LIGHT_MS);
  try {
    const q = query({
      prompt: `${say('The most recent messages of the conversation, oldest first:', 'As mensagens mais recentes da conversa, da mais antiga à mais nova:')}\n<conversation>\n${recent}\n</conversation>\n\n${prompt}`,
      options: {
        ...(process.env.CW_CLAUDE_BIN ? { pathToClaudeCodeExecutable: process.env.CW_CLAUDE_BIN } : {}),
        model: LIGHT_MODEL, systemPrompt: say('You explain one point of a conversation between a user and a coding assistant.', 'Você explica um ponto de uma conversa entre um usuário e um assistente de código.'), tools: [], allowedTools: [],
        maxTurns: 1, settingSources: [], persistSession: false, strictMcpConfig: true, mcpServers: {}, cwd: homedir(), env, abortController: abort,
      },
    });
    for await (const m of q) {
      if (m.type !== 'result') continue;
      if (m.subtype === 'success' && !m.is_error && m.result.trim()) return m.result;
      throw new Error(m.subtype === 'success' ? tr('The answer came back empty') : m.subtype);
    }
    throw new Error(abort.signal.aborted ? tr('Stopped') : tr('No answer'));
  } finally {
    clearTimeout(timer);
  }
}

export type ExplainRequest = { thread: string; excerpt: string; turns: ExplainTurn[]; question: string };
// A throwaway fork of the session that answers one prompt; throws with the reason when there is no answer.
export type Fork = (prompt: string, abort: AbortController) => Promise<string>;

// One question of the side conversation: the opening explanation or a follow-up. The text goes out first, the drawing after.
export async function explain(sessionId: string, req: ExplainRequest, fork: Fork, abort: AbortController, reply: (e: ExplainEvent) => void, accountId = 'main') {
  const index = req.turns.length;
  const base = { sessionId, thread: req.thread, index };
  let answer: string;
  try {
    answer = await fork(promptFor(req.excerpt.trim().slice(0, MAX_EXCERPT), req.turns, req.question.trim()), abort);
  } catch (err) {
    return reply({ type: 'explain-error', ...base, error: err instanceof Error ? err.message : String(err) });
  }
  const svg = SVG_FENCE.exec(answer)?.[1];
  reply({ type: 'explain-answer', ...base, text: answer.replace(SVG_FENCE, '').trim() });
  if (svg === undefined || abort.signal.aborted) return;

  // First version on screen right away; the reviewed one replaces it when ready.
  await mkdir(DRAWINGS, { recursive: true });
  const file = join(DRAWINGS, `${req.thread.replace(/[^\w-]/g, '').slice(0, 40)}-${index}`);
  try {
    if (!(await rasterize(svg, file))) return;
    reply({ type: 'explain-drawing', ...base, svg });
    const corrected = await review(file, abort, accountId);
    if (corrected === null || abort.signal.aborted) return;
    if (await rasterize(corrected, file)) reply({ type: 'explain-drawing', ...base, svg: corrected });
  } finally {
    await rm(`${file}.svg`, { force: true });
    await rm(`${file}.png`, { force: true });
  }
}
