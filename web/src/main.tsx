import { loadCatalog } from './i18n.ts';
import './styles.css';

// The app loads after its texts, since modules read them while they load.
void loadCatalog().then(() => import('./entry.tsx'));
