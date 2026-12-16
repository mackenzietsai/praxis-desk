/**
 * Page icons: an emoji, or one of the app's line icons with an optional
 * colour ("icon:book-open" or "icon:book-open:blue").
 */

import { PALETTE, colorVar, type ColorKey } from './colors';
import { PAGE_ICONS, PAGE_ICON_GROUPS, PAGE_ICON_GROUP_LABELS, type PageIconDef } from './page-icons-data';
import { NOTION_ICONS, type NotionIconDef } from './notion-icons-data';

export { PAGE_ICONS, PAGE_ICON_GROUPS, PAGE_ICON_GROUP_LABELS, NOTION_ICONS };

const BY_NAME = new Map<string, PageIconDef>(PAGE_ICONS.map((i) => [i.name, i]));
const NOTION_BY_NAME = new Map<string, NotionIconDef>(NOTION_ICONS.map((i) => [i.name, i]));
const NOTION_COLOR_MAP: Record<string, string | null> = {
  red: 'notion-red',
  orange: 'notion-orange',
  brown: 'notion-brown',
  yellow: 'notion-yellow',
  green: 'notion-green',
  teal: 'teal',
  blue: 'notion-blue',
  indigo: 'indigo',
  purple: 'notion-purple',
  pink: 'notion-pink',
  gray: 'notion-gray',
  lightgray: 'notion-lightgray',
};

export type ParsedIcon =
  | { kind: 'emoji'; text: string }
  | { kind: 'icon'; def: { svg: string }; color: string | null; filled?: boolean; viewBox?: string }
  | { kind: 'url'; url: string };

/** What a stored icon is, or null for none (or a line icon this version doesn't know). */
export function parseIcon(value: string | null | undefined): ParsedIcon | null {
  if (!value) return null;
  if (value.startsWith('/icons/') || value.startsWith('https://app.notion.com/icons/')) {
    const fn = value.startsWith('/icons/')
      ? value.slice('/icons/'.length)
      : value.slice('https://app.notion.com/icons/'.length);
    const stem = fn.replace(/\.svg$/i, '');
    const parts = stem.split('_');
    const maybeColor = parts.length > 1 ? parts[parts.length - 1] : '';
    const hasColor = maybeColor in NOTION_COLOR_MAP;
    const base = hasColor ? parts.slice(0, -1).join('_') : stem;
    const ndef = NOTION_BY_NAME.get(`notion:${base}`);
    if (ndef) {
      return {
        kind: 'icon',
        def: ndef,
        color: hasColor ? (NOTION_COLOR_MAP[maybeColor] ?? null) : null,
        filled: true,
        viewBox: ndef.viewBox,
      };
    }
    return { kind: 'url', url: `/notion-icons/${fn}` };
  }
  if (/^(https?:\/\/|\/api\/files\/|\/notion-icons\/|data:image\/)/.test(value)) return { kind: 'url', url: value };
  if (!value.startsWith('icon:')) return { kind: 'emoji', text: value };
  const parts = value.split(':');
  if (parts[1] === 'notion' && parts[2]) {
    const ndef = NOTION_BY_NAME.get(`notion:${parts[2]}`);
    const col = parts[3] || null;
    return ndef ? { kind: 'icon', def: ndef, color: col, filled: true, viewBox: ndef.viewBox } : null;
  }
  const [, name, color] = parts;
  const def = BY_NAME.get(name);
  return def ? { kind: 'icon', def, color: color || null } : null;
}

export const lineIcon = (name: string, color?: string | null) => (color ? `icon:${name}:${color}` : `icon:${name}`);

/** The icon as text, where only text fits (calendar chips, window titles): an emoji, or nothing. */
export const iconText = (value: string | null | undefined) => (value && !value.startsWith('icon:') && !value.startsWith('/') ? value : '');

/** Colours a line icon can take (none means it follows the text). */
export type IconColor = Exclude<ColorKey, 'gray'>;
export const ICON_COLORS = PALETTE.map((c) => c.key).filter((k): k is IconColor => k !== 'gray');

/** A random line icon in a random colour, for "Add icon". */
export function randomIcon(): string {
  const pool = PAGE_ICONS.filter((i) => i.group !== 'life');
  const def = pool[Math.floor(Math.random() * pool.length)];
  return lineIcon(def.name, ICON_COLORS[Math.floor(Math.random() * ICON_COLORS.length)]);
}

/**
 * Draws an icon into a plain element (for editor node views, outside Svelte). Nothing from the stored value
 * reaches the markup: the glyph comes from the app's own table, and the colour goes through the palette's
 * allowlist (`colorVar`) onto an element's style, so a value from another computer can't inject anything.
 */
export function renderIcon(el: HTMLElement, value: string | null | undefined) {
  const parsed = parseIcon(value);
  if (parsed?.kind === 'url') {
    const img = document.createElement('img');
    img.className = 'page-glyph';
    img.src = parsed.url;
    img.alt = '';
    img.draggable = false;
    el.replaceChildren(img);
    return;
  }
  if (parsed?.kind !== 'icon') {
    el.textContent = parsed?.text ?? '';
    return;
  }
  if (parsed.filled) {
    el.innerHTML = `<svg class="page-glyph notion-glyph" viewBox="${parsed.viewBox ?? '0 0 20 20'}" fill="currentColor" aria-hidden="true">${parsed.def.svg}</svg>`;
  } else {
    el.innerHTML = `<svg class="page-glyph" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${parsed.def.svg}</svg>`;
  }
  if (parsed.color) (el.firstElementChild as SVGElement | null)?.style.setProperty('color', colorVar(parsed.color));
}
