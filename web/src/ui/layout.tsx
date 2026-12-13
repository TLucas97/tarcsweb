import { tr } from '../i18n.ts';
import { InlineText } from '../InlineText.tsx';
import { Card, UiKey } from './card.tsx';
import { defineUi } from './define.ts';
import { rise, type Stage } from './motion.ts';
import { visuals } from './visuals.ts';
import { schemas } from './schemas.ts';

const enter: Stage = root => rise(root.querySelectorAll('.ub-layout-takeaway'), { duration: 280 }, 4);

export const layout = defineUi({
  schema: schemas.layout,
  label: tr('Building visual…'),
  Component({ b }) {
    const { Component: Visual } = visuals[b.block.type];
    return (
      <Card title={b.title} label={tr('Takeaway')} stage={enter} className="ub-layout">
        <div className="ub-layout-grid">
          <div className="ub-layout-takeaway" dir="auto"><InlineText>{b.takeaway}</InlineText></div>
          <div className="ub-layout-visual">
            <UiKey.Provider value={b.block.source}><Visual b={b.block.data} /></UiKey.Provider>
          </div>
        </div>
      </Card>
    );
  },
});
