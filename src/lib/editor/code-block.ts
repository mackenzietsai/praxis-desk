import CodeBlock from '@tiptap/extension-code-block';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import type { Node as PmNode } from '@tiptap/pm/model';
import { common, createLowlight } from 'lowlight';

const CODE_LANGS = [
  ['', 'Plain text'],
  ['typescript', 'TypeScript'],
  ['javascript', 'JavaScript'],
  ['python', 'Python'],
  ['rust', 'Rust'],
  ['bash', 'Bash'],
  ['json', 'JSON'],
  ['sql', 'SQL'],
  ['html', 'HTML'],
  ['css', 'CSS'],
  ['markdown', 'Markdown'],
  ['yaml', 'YAML'],
  ['go', 'Go'],
  ['swift', 'Swift'],
  ['mermaid', 'Mermaid'],
] as const;

const LANG_ALIAS: Record<string, string> = {
  html: 'xml',
  ts: 'typescript',
  js: 'javascript',
  py: 'python',
  rs: 'rust',
  sh: 'bash',
  shell: 'bash',
  zsh: 'bash',
  yml: 'yaml',
};

const low = createLowlight(common);
const HIGHLIGHT_KEY = new PluginKey('notionCodeHighlight');

function collectDecorations(doc: PmNode): DecorationSet {
  const decos: Decoration[] = [];
  doc.descendants((node, pos) => {
    if (node.type.name !== 'codeBlock') return true;
    const rawLang = String(node.attrs.language ?? '').trim().toLowerCase();
    const lang = LANG_ALIAS[rawLang] ?? rawLang;
    if (!lang || lang === 'mermaid' || !low.registered(lang)) return false;
    const text = node.textContent;
    if (!text || text.length > 40_000) return false;
    let offset = pos + 1;
    const tree = low.highlight(lang, text);
    const walk = (children: any[], classes: string[]) => {
      for (const ch of children) {
        if (ch.type === 'text' && typeof ch.value === 'string') {
          const len = ch.value.length;
          if (len > 0 && classes.length > 0) {
            decos.push(Decoration.inline(offset, offset + len, { class: classes.join(' ') }));
          }
          offset += len;
        } else if (ch.type === 'element' && Array.isArray(ch.children)) {
          const cls = Array.isArray(ch.properties?.className)
            ? ch.properties.className.filter((c: unknown): c is string => typeof c === 'string')
            : [];
          walk(ch.children, cls.length ? [...classes, ...cls] : classes);
        }
      }
    };
    walk(tree.children as any[], []);
    return false;
  });
  return DecorationSet.create(doc, decos);
}

let mmdCounter = 0;

/** Code block with Notion-style language picker, Copy button, lowlight tokens, and Mermaid preview. */
export const NotionCodeBlock = CodeBlock.extend({
  addProseMirrorPlugins() {
    const parentPlugins = this.parent?.() ?? [];
    const hlPlugin = new Plugin({
      key: HIGHLIGHT_KEY,
      state: {
        init: (_, { doc }) => collectDecorations(doc),
        apply: (tr, old) => (tr.docChanged ? collectDecorations(tr.doc) : old),
      },
      props: {
        decorations(state) {
          return this.getState(state);
        },
      },
    });
    return [...parentPlugins, hlPlugin];
  },

  addNodeView() {
    return ({ node, getPos, editor }) => {
      const wrap = document.createElement('div');
      wrap.className = 'code-wrap';

      const bar = document.createElement('div');
      bar.className = 'code-bar';
      bar.contentEditable = 'false';

      const sel = document.createElement('select');
      sel.className = 'code-lang';
      sel.setAttribute('aria-label', 'Code language');
      for (const [val, label] of CODE_LANGS) {
        const opt = document.createElement('option');
        opt.value = val;
        opt.textContent = label;
        sel.appendChild(opt);
      }
      let curLang = String(node.attrs.language ?? '').toLowerCase();
      if (curLang && !CODE_LANGS.some(([v]) => v === curLang)) {
        const custom = document.createElement('option');
        custom.value = curLang;
        custom.textContent = curLang;
        sel.appendChild(custom);
      }
      sel.value = curLang;
      sel.disabled = !editor.isEditable;
      sel.onchange = () => {
        const pos = getPos();
        if (typeof pos !== 'number') return;
        editor.view.dispatch(editor.state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, language: sel.value || null }));
      };

      const copyBtn = document.createElement('button');
      copyBtn.type = 'button';
      copyBtn.className = 'code-copy';
      copyBtn.textContent = 'Copy';
      copyBtn.onclick = () => {
        void navigator.clipboard?.writeText(node.textContent || '').then(() => {
          copyBtn.textContent = 'Copied';
          setTimeout(() => { copyBtn.textContent = 'Copy'; }, 1400);
        }).catch(() => {});
      };

      const pre = document.createElement('pre');
      pre.setAttribute('spellcheck', 'false');
      const code = document.createElement('code');
      pre.appendChild(code);

      const diagram = document.createElement('div');
      diagram.className = 'code-mermaid';
      diagram.contentEditable = 'false';
      diagram.hidden = curLang !== 'mermaid';

      let lastRendered = '';
      let mmdTimer: ReturnType<typeof setTimeout> | undefined;
      let destroyed = false;

      const renderMermaid = async () => {
        const lang = String(node.attrs.language ?? '').toLowerCase();
        diagram.hidden = lang !== 'mermaid';
        if (lang !== 'mermaid') return;
        const src = node.textContent || '';
        if (!src.trim()) {
          lastRendered = '';
          diagram.replaceChildren();
          return;
        }
        if (src === lastRendered && diagram.childElementCount > 0) return;
        try {
          const mermaid = (await import('mermaid')).default;
          const dark = document.documentElement.dataset.theme === 'dark';
          mermaid.initialize({ startOnLoad: false, securityLevel: 'strict', theme: dark ? 'dark' : 'neutral' });
          const { svg } = await mermaid.render(`mmd-${++mmdCounter}`, src);
          if (!destroyed) {
            diagram.innerHTML = svg;
            lastRendered = src;
          }
        } catch (err) {
          if (!destroyed) {
            diagram.textContent = String((err as Error)?.message ?? err);
          }
        }
      };

      if (curLang === 'mermaid') void renderMermaid();

      bar.append(sel, copyBtn);
      wrap.append(bar, pre, diagram);

      return {
        dom: wrap,
        contentDOM: code,
        update(updated) {
          if (updated.type.name !== 'codeBlock') return false;
          node = updated;
          curLang = String(updated.attrs.language ?? '').toLowerCase();
          if (sel.value !== curLang) sel.value = curLang;
          diagram.hidden = curLang !== 'mermaid';
          if (curLang === 'mermaid') {
            clearTimeout(mmdTimer);
            mmdTimer = setTimeout(() => { void renderMermaid(); }, 180);
          }
          return true;
        },
        destroy() {
          destroyed = true;
          clearTimeout(mmdTimer);
        },
        ignoreMutation(m) {
          return bar.contains(m.target) || diagram.contains(m.target);
        },
      };
    };
  },
});
