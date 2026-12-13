import type { ToolCategory } from '../protocol.ts';

export const waitsForUser = /^(?:AskUserQuestion|ExitPlanMode|mcp__app__(?:ask_(?:round|prototype|checklist|upload|predict|choice)|practice_wait))$/;
const build = /(?:^|[\s/;&|])(?:tsc|vue-tsc|vite\s+build|next\s+build|cargo\s+(?:build|check|test|nextest|install)|(?:npm|pnpm|yarn|bun)\s+(?:run\s+)?(?:i|install|ci|build|test|typecheck|check|add)|gradlew?|make|cmake|pytest|jest|vitest|mocha|playwright\s+test|go\s+(?:test|build)|node\s+--test|pip3?\s+install)\b/;
const dev = /(?:^|[\s/;&|])(?:vite|next\s+(?:dev|start)|(?:npm|pnpm|yarn|bun)\s+(?:run\s+)?(?:dev|start|serve)|expo\s+start|webpack-dev-server)\b/;

export function categorize(tool: string, summary = '', check = false) {
  const [, server, short = tool] = /^mcp__(.+?)__(.+)$/.exec(tool) ?? [];
  let category: ToolCategory;
  const command = summary.trim();
  if (tool === 'Bash' || tool === 'shell') category = build.test(command) ? 'build' : dev.test(command) ? 'devserver' : 'shell';
  else if (['panel-playwright', 'panel-devtools', 'claude-in-chrome'].includes(server)) category = 'browser';
  else if (check && (tool === 'mcp__app__ask_prototype' || tool === 'mcp__replay__open')) category = 'capture';
  else if (waitsForUser.test(tool)) category = 'user';
  else if (/^(?:render_ui|show_image|browser_record|recording|screenshot|take_screenshot|capture_screenshot)$/.test(short)) category = 'capture';
  else if (tool === 'mcp__app__code') category = 'code';
  else if (/^(?:Agent|Task|codex_agent|opencode_agent|claude_agent)$/.test(short) || tool.startsWith('codex:')) category = 'agent';
  else if (/^(?:Read|Edit|Write|Grep|Glob|NotebookEdit|MultiEdit)$/.test(tool)) category = 'file';
  else if (/^(?:WebSearch|WebFetch)$/.test(tool)) category = 'web';
  else category = server ? 'mcp' : 'other';
  const label = (tool === 'Bash' || tool === 'shell' ? command.split(/\r?\n/, 1)[0] || short : short).slice(0, 80);
  return { category, label, server };
}
