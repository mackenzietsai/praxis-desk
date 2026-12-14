import { split } from '../split.svelte';
import { store } from '../store.svelte';
import { ui } from '../ui.svelte';
import type { DbView } from '../types';

/** Open a database row page according to the view's `openIn` mode ('side' | 'center' | 'full'). */
export function openRowPage(id: string, view?: DbView | null, forceFull = false) {
  const mode = forceFull ? 'full' : (view?.config.openIn ?? 'full');
  if (mode === 'center') {
    ui.centerPeek = id;
  } else if (mode === 'side') {
    split.show(id);
  } else {
    store.open(id);
  }
}
