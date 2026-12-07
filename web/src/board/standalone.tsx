import { tr, loadCatalog } from '../i18n.ts';
import '../styles.css';

void loadCatalog().then(() => {
  document.title = tr('board##document');
  return import('./standaloneEntry.tsx');
});
