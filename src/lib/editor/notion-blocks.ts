import { Node, mergeAttributes, InputRule } from '@tiptap/core';
import { Details } from '@tiptap/extension-details';
import { TextSelection } from '@tiptap/pm/state';
import { store } from '../store.svelte';
import { renderIcon } from '../page-icon';

declare module '@tiptap/core' {
  interface Commands<ReturnType> {
    notionDetails: {
      setToggleHeading: (level: 1 | 2 | 3) => ReturnType;
    };
    tableOfContents: {
      insertTableOfContents: () => ReturnType;
    };
    breadcrumb: {
      insertBreadcrumb: () => ReturnType;
    };
    webBookmark: {
      insertWebBookmark: (url?: string) => ReturnType;
    };
    embedBlock: {
      insertEmbedBlock: (kind?: 'embed' | 'video' | 'audio', url?: string) => ReturnType;
    };
  }
}

/**
 * Notion-style Details extension supporting both normal Toggle lists
 * and Toggle Headings (H1/H2/H3) with `# >`, `## >`, `### >` shortcuts.
 */
export const NotionDetails = Details.extend({
  addAttributes() {
    return {
      ...this.parent?.(),
      headingLevel: {
        default: null,
        parseHTML: (el) => {
          const v = Number(el.getAttribute('data-heading-level'));
          return v === 1 || v === 2 || v === 3 ? v : null;
        },
        renderHTML: (attrs) =>
          attrs.headingLevel ? { 'data-heading-level': String(attrs.headingLevel) } : {},
      },
    };
  },

  addCommands() {
    return {
      ...this.parent?.(),
      setToggleHeading:
        (level: 1 | 2 | 3) =>
        ({ chain }) =>
          chain()
            .setParagraph()
            .setDetails()
            .updateAttributes('details', { open: true, headingLevel: level })
            .run(),
    };
  },

  addInputRules() {
    const parent = this.parent?.() ?? [];
    const makeRule = (hashes: string, level: 1 | 2 | 3) =>
      new InputRule({
        find: new RegExp(`^${hashes}\\s>\\s$`),
        handler: ({ range, chain }) => {
          chain()
            .deleteRange(range)
            .setParagraph()
            .setDetails()
            .updateAttributes('details', { open: true, headingLevel: level })
            .run();
        },
      });
    return [...parent, makeRule('#', 1), makeRule('##', 2), makeRule('###', 3)];
  },
});

/** Live auto-updating Notion-style Table of Contents block. */
export const TableOfContents = Node.create({
  name: 'tableOfContents',
  group: 'block',
  atom: true,
  selectable: true,
  draggable: true,

  parseHTML: () => [{ tag: 'div[data-toc]' }],
  renderHTML: ({ HTMLAttributes }) => ['div', mergeAttributes(HTMLAttributes, { 'data-toc': '', class: 'td-toc' })],

  addCommands() {
    return {
      insertTableOfContents:
        () =>
        ({ chain }) =>
          chain().insertContent([{ type: 'tableOfContents' }, { type: 'paragraph' }]).run(),
    };
  },

  addNodeView() {
    return ({ editor }) => {
      const dom = document.createElement('div');
      dom.className = 'td-toc';
      dom.contentEditable = 'false';

      const render = () => {
        const items: { level: number; text: string; pos: number }[] = [];
        editor.state.doc.descendants((n, pos) => {
          if (n.type.name === 'heading') {
            const text = n.textContent.trim();
            if (text) items.push({ level: Number(n.attrs.level) || 1, text, pos });
          } else if (n.type.name === 'details' && n.attrs.headingLevel) {
            const sum = n.firstChild;
            const text = sum?.textContent.trim() ?? '';
            if (text) items.push({ level: Number(n.attrs.headingLevel), text, pos });
          }
        });

        dom.innerHTML = '';
        if (items.length === 0) {
          const empty = document.createElement('div');
          empty.className = 'td-toc-empty';
          empty.textContent = 'Add headings to create a table of contents...';
          dom.appendChild(empty);
          return;
        }
        const minLevel = Math.min(...items.map((i) => i.level));
        for (const item of items) {
          const btn = document.createElement('button');
          btn.type = 'button';
          btn.className = 'td-toc-item';
          btn.style.paddingLeft = `${(item.level - minLevel) * 20}px`;
          btn.textContent = item.text;
          btn.addEventListener('click', (e) => {
            e.preventDefault();
            e.stopPropagation();
            const targetDom = editor.view.nodeDOM(item.pos) as HTMLElement | null;
            targetDom?.scrollIntoView({ behavior: 'smooth', block: 'center' });
          });
          dom.appendChild(btn);
        }
      };

      render();
      editor.on('update', render);

      return {
        dom,
        destroy: () => editor.off('update', render),
        stopEvent: () => true,
        ignoreMutation: () => true,
      };
    };
  },
});

/** Live Notion-style Breadcrumb block showing the current page's ancestor path. */
export const Breadcrumb = Node.create({
  name: 'breadcrumb',
  group: 'block',
  atom: true,
  selectable: true,
  draggable: true,

  parseHTML: () => [{ tag: 'div[data-breadcrumb]' }],
  renderHTML: ({ HTMLAttributes }) => ['div', mergeAttributes(HTMLAttributes, { 'data-breadcrumb': '', class: 'td-breadcrumb' })],

  addCommands() {
    return {
      insertBreadcrumb:
        () =>
        ({ chain }) =>
          chain().insertContent([{ type: 'breadcrumb' }, { type: 'paragraph' }]).run(),
    };
  },

  addNodeView() {
    return () => {
      const dom = document.createElement('div');
      dom.className = 'td-breadcrumb';
      dom.contentEditable = 'false';

      const chain: { id: string; title: string; icon: string }[] = [];
      let cur = store.currentId ? store.byId.get(store.currentId) : undefined;
      const seen = new Set<string>();
      while (cur && !seen.has(cur.id)) {
        seen.add(cur.id);
        chain.unshift({ id: cur.id, title: cur.title || 'Untitled', icon: cur.icon || '' });
        cur = cur.parentId ? store.byId.get(cur.parentId) : undefined;
      }

      if (chain.length === 0) {
        dom.textContent = 'Workspace';
      } else {
        chain.forEach((p, idx) => {
          if (idx > 0) {
            const sep = document.createElement('span');
            sep.className = 'td-bc-sep';
            sep.textContent = '/';
            dom.appendChild(sep);
          }
          const btn = document.createElement('button');
          btn.type = 'button';
          btn.className = idx === chain.length - 1 ? 'td-bc-item current' : 'td-bc-item';
          if (p.icon) {
            const ic = document.createElement('span');
            ic.className = 'td-bc-icon';
            renderIcon(ic, p.icon);
            btn.appendChild(ic);
          }
          const lbl = document.createElement('span');
          lbl.textContent = p.title;
          btn.appendChild(lbl);
          btn.addEventListener('click', (e) => {
            e.preventDefault();
            e.stopPropagation();
            if (p.id !== store.currentId) store.open(p.id);
          });
          dom.appendChild(btn);
        });
      }

      return { dom, stopEvent: () => true, ignoreMutation: () => true };
    };
  },
});

/** Notion-style Web Bookmark card block. */
export const WebBookmark = Node.create({
  name: 'webBookmark',
  group: 'block',
  atom: true,
  selectable: true,
  draggable: true,

  addAttributes() {
    return {
      url: { default: '' },
      title: { default: '' },
      description: { default: '' },
    };
  },

  parseHTML: () => [{ tag: 'div[data-bookmark]' }],
  renderHTML: ({ HTMLAttributes }) => ['div', mergeAttributes(HTMLAttributes, { 'data-bookmark': '', class: 'td-bookmark' })],

  addCommands() {
    return {
      insertWebBookmark:
        (url = '') =>
        ({ chain }) =>
          chain().insertContent([{ type: 'webBookmark', attrs: { url } }, { type: 'paragraph' }]).run(),
    };
  },

  addNodeView() {
    return ({ node, editor, getPos }) => {
      let curNode = node;
      const dom = document.createElement('div');
      dom.className = 'td-bookmark';
      dom.contentEditable = 'false';

      const saveUrl = (raw: string) => {
        const trimmed = raw.trim();
        if (!trimmed) return;
        const normalized = /^https?:\/\//i.test(trimmed) ? trimmed : `https://${trimmed}`;
        let title = normalized;
        try {
          title = new URL(normalized).hostname.replace(/^www\./, '');
        } catch {
          /* keep raw */
        }
        const pos = typeof getPos === 'function' ? getPos() : undefined;
        if (pos != null) {
          editor.view.dispatch(
            editor.view.state.tr.setNodeMarkup(pos, undefined, { ...curNode.attrs, url: normalized, title }),
          );
        }
      };

      const render = (editing = false) => {
        dom.innerHTML = '';
        const url = String(curNode.attrs.url || '').trim();
        if (!url || editing) {
          const form = document.createElement('form');
          form.className = 'td-embed-form';
          const input = document.createElement('input');
          input.type = 'url';
          input.placeholder = 'Paste a link to create a web bookmark...';
          input.value = url;
          const btn = document.createElement('button');
          btn.type = 'submit';
          btn.className = 'btn small primary';
          btn.textContent = 'Create bookmark';
          form.append(input, btn);
          form.addEventListener('submit', (e) => {
            e.preventDefault();
            saveUrl(input.value);
          });
          dom.appendChild(form);
          if (!url) setTimeout(() => input.focus(), 10);
          return;
        }

        let host = url;
        try {
          host = new URL(url).hostname;
        } catch {
          /* ignore */
        }

        const card = document.createElement('a');
        card.className = 'td-bm-card';
        card.href = url;
        card.target = '_blank';
        card.rel = 'noopener noreferrer';

        const info = document.createElement('div');
        info.className = 'td-bm-info';
        const titleEl = document.createElement('div');
        titleEl.className = 'td-bm-title';
        titleEl.textContent = String(curNode.attrs.title || host);
        const urlRow = document.createElement('div');
        urlRow.className = 'td-bm-url';
        const fav = document.createElement('img');
        fav.className = 'td-bm-fav';
        fav.src = `https://www.google.com/s2/favicons?domain=${encodeURIComponent(host)}&sz=32`;
        fav.alt = '';
        const urlTxt = document.createElement('span');
        urlTxt.textContent = url;
        urlRow.append(fav, urlTxt);
        info.append(titleEl, urlRow);
        card.appendChild(info);

        const editBtn = document.createElement('button');
        editBtn.type = 'button';
        editBtn.className = 'td-bm-edit';
        editBtn.textContent = 'Edit';
        editBtn.addEventListener('click', (e) => {
          e.preventDefault();
          e.stopPropagation();
          render(true);
        });

        dom.append(card, editBtn);
      };

      render();

      return {
        dom,
        update(updated) {
          if (updated.type.name !== 'webBookmark') return false;
          curNode = updated;
          render();
          return true;
        },
        stopEvent: () => true,
        ignoreMutation: () => true,
      };
    };
  },
});

function toEmbedUrl(raw: string): { mode: 'video' | 'audio' | 'iframe'; src: string } {
  const u = raw.trim();
  if (/\.(mp4|webm|mov|m4v)(\?.*)?$/i.test(u)) return { mode: 'video', src: u };
  if (/\.(mp3|wav|m4a|ogg|flac|aac)(\?.*)?$/i.test(u)) return { mode: 'audio', src: u };
  const yt = u.match(/(?:youtube\.com\/watch\?v=|youtu\.be\/|youtube\.com\/embed\/)([A-Za-z0-9_-]{11})/);
  if (yt) return { mode: 'iframe', src: `https://www.youtube.com/embed/${yt[1]}` };
  const vimeo = u.match(/vimeo\.com\/(\d+)/);
  if (vimeo) return { mode: 'iframe', src: `https://player.vimeo.com/video/${vimeo[1]}` };
  return { mode: 'iframe', src: u };
}

/** Notion-style Video / Audio / Generic Embed block. */
export const EmbedBlock = Node.create({
  name: 'embedBlock',
  group: 'block',
  atom: true,
  selectable: true,
  draggable: true,

  addAttributes() {
    return {
      url: { default: '' },
      kind: { default: 'embed' },
    };
  },

  parseHTML: () => [{ tag: 'div[data-embed]' }],
  renderHTML: ({ HTMLAttributes }) => ['div', mergeAttributes(HTMLAttributes, { 'data-embed': '', class: 'td-embed' })],

  addCommands() {
    return {
      insertEmbedBlock:
        (kind: 'embed' | 'video' | 'audio' = 'embed', url = '') =>
        ({ chain }) =>
          chain().insertContent([{ type: 'embedBlock', attrs: { kind, url } }, { type: 'paragraph' }]).run(),
    };
  },

  addNodeView() {
    return ({ node, editor, getPos }) => {
      let curNode = node;
      const dom = document.createElement('div');
      dom.className = 'td-embed';
      dom.contentEditable = 'false';

      const saveUrl = (raw: string) => {
        const trimmed = raw.trim();
        if (!trimmed) return;
        const normalized = /^https?:\/\//i.test(trimmed) ? trimmed : `https://${trimmed}`;
        const pos = typeof getPos === 'function' ? getPos() : undefined;
        if (pos != null) {
          editor.view.dispatch(
            editor.view.state.tr.setNodeMarkup(pos, undefined, { ...curNode.attrs, url: normalized }),
          );
        }
      };

      const render = (editing = false) => {
        dom.innerHTML = '';
        const url = String(curNode.attrs.url || '').trim();
        const kind = String(curNode.attrs.kind || 'embed');
        if (!url || editing) {
          const form = document.createElement('form');
          form.className = 'td-embed-form';
          const input = document.createElement('input');
          input.type = 'url';
          input.placeholder =
            kind === 'video'
              ? 'Paste a YouTube, Vimeo, or MP4 video link...'
              : kind === 'audio'
                ? 'Paste an MP3, WAV, or audio link...'
                : 'Paste a link to embed...';
          input.value = url;
          const btn = document.createElement('button');
          btn.type = 'submit';
          btn.className = 'btn small primary';
          btn.textContent = 'Embed link';
          form.append(input, btn);
          form.addEventListener('submit', (e) => {
            e.preventDefault();
            saveUrl(input.value);
          });
          dom.appendChild(form);
          if (!url) setTimeout(() => input.focus(), 10);
          return;
        }

        const resolved = toEmbedUrl(url);
        if (resolved.mode === 'video' || (kind === 'video' && /\.(mp4|webm|mov)/i.test(url))) {
          const v = document.createElement('video');
          v.controls = true;
          v.src = resolved.src;
          v.className = 'td-embed-video';
          dom.appendChild(v);
        } else if (resolved.mode === 'audio' || kind === 'audio') {
          const a = document.createElement('audio');
          a.controls = true;
          a.src = resolved.src;
          a.className = 'td-embed-audio';
          dom.appendChild(a);
        } else {
          const iframe = document.createElement('iframe');
          iframe.src = resolved.src;
          iframe.className = 'td-embed-frame';
          iframe.allowFullscreen = true;
          iframe.loading = 'lazy';
          dom.appendChild(iframe);
        }

        const editBtn = document.createElement('button');
        editBtn.type = 'button';
        editBtn.className = 'td-bm-edit';
        editBtn.textContent = 'Change URL';
        editBtn.addEventListener('click', (e) => {
          e.preventDefault();
          e.stopPropagation();
          render(true);
        });
        dom.appendChild(editBtn);
      };

      render();

      return {
        dom,
        update(updated) {
          if (updated.type.name !== 'embedBlock') return false;
          curNode = updated;
          render();
          return true;
        },
        stopEvent: () => true,
        ignoreMutation: () => true,
      };
    };
  },
});

/** Helper to place text cursor inside the first editable child of a callout. */
export function focusInsideBlock(editor: import('@tiptap/core').Editor, pos: number) {
  const $p = editor.state.doc.resolve(Math.min(pos + 1, editor.state.doc.content.size));
  editor.view.dispatch(editor.state.tr.setSelection(TextSelection.near($p)));
  editor.commands.focus();
}
