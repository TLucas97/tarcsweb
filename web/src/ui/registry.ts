import type { UiDef } from './define.ts';
import { layout } from './layout.tsx';
import type { UiType } from './schemas.ts';
import { visuals } from './visuals.ts';

// Layout uses the leaf registry so neither the import graph nor the rendered tree recurses.
export const registry: Record<UiType, UiDef> = { ...visuals, layout };
