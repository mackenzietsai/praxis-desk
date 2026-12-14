import { databases } from '../databases.svelte';
import { matches, ruleActive } from './query';
import type { ConditionalColorRule, DbRow, Property } from '../types';

export const COND_COLORS = [
  { id: 'gray', label: 'Gray', bg: 'rgba(145, 145, 142, 0.14)' },
  { id: 'brown', label: 'Brown', bg: 'rgba(186, 133, 111, 0.16)' },
  { id: 'orange', label: 'Orange', bg: 'rgba(217, 133, 56, 0.16)' },
  { id: 'yellow', label: 'Yellow', bg: 'rgba(202, 152, 73, 0.17)' },
  { id: 'green', label: 'Green', bg: 'rgba(82, 158, 114, 0.16)' },
  { id: 'blue', label: 'Blue', bg: 'rgba(51, 126, 169, 0.16)' },
  { id: 'purple', label: 'Purple', bg: 'rgba(144, 101, 176, 0.16)' },
  { id: 'pink', label: 'Pink', bg: 'rgba(193, 76, 138, 0.16)' },
  { id: 'red', label: 'Red', bg: 'rgba(212, 76, 71, 0.16)' },
] as const;

export function orderedViewProps(allProps: Property[], order?: string[], keepTitleFirst = false): Property[] {
  if (!order?.length) return allProps;
  const rank = new Map(order.map((id, i) => [id, i]));
  return [...allProps].sort((a, b) => {
    if (keepTitleFirst) {
      if (a.type === 'title' && b.type !== 'title') return -1;
      if (b.type === 'title' && a.type !== 'title') return 1;
    }
    const ra = rank.get(a.id) ?? 1e9;
    const rb = rank.get(b.id) ?? 1e9;
    if (ra !== rb) return ra - rb;
    return (a.sortKey ?? '').localeCompare(b.sortKey ?? '');
  });
}

export function rowConditionalColor(dbId: string, row: DbRow, rules?: ConditionalColorRule[]): string | null {
  if (!rules?.length) return null;
  const ctx = databases.ctx(dbId);
  for (const r of rules) {
    if (r.disabled || !r.color || r.color === 'default') continue;
    const p = databases.prop(dbId, r.prop);
    if (!p) continue;
    const filterRule = { id: r.id, prop: r.prop, op: r.op, value: r.value };
    if (!ruleActive(filterRule, p, ctx)) continue;
    if (matches(row, filterRule, p, ctx)) return r.color;
  }
  return null;
}

export function rowsToMarkdown(dbId: string, props: Property[], rows: DbRow[]): string {
  const ctx = databases.ctx(dbId);
  const esc = (s: string) => s.replace(/\|/g, '\\|').replace(/\r?\n/g, ' ');
  const header = `| ${props.map((p) => esc(p.name)).join(' | ')} |`;
  const sep = `| ${props.map(() => '---').join(' | ')} |`;
  const lines = rows.map((row) => `| ${props.map((p) => esc(ctx.text(row, p))).join(' | ')} |`);
  return [header, sep, ...lines].join('\n');
}
