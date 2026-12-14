import { Node, mergeAttributes } from '@tiptap/core';
import { t } from '../i18n';
import { ui } from '../ui.svelte';
import { renderIcon } from '../page-icon';

declare module '@tiptap/core' {
  interface Commands<ReturnType> {
    callout: {
      setCallout: () => ReturnType;
    };
  }
}

export const CALLOUT_COLORS = [
  { id: 'default', label: 'Default', hex: 'transparent' },
  { id: 'gray', label: 'Gray', hex: 'rgba(145, 145, 142, 0.35)' },
  { id: 'brown', label: 'Brown', hex: 'rgba(186, 133, 111, 0.38)' },
  { id: 'orange', label: 'Orange', hex: 'rgba(217, 133, 56, 0.38)' },
  { id: 'yellow', label: 'Yellow', hex: 'rgba(202, 152, 73, 0.4)' },
  { id: 'green', label: 'Green', hex: 'rgba(82, 158, 114, 0.38)' },
  { id: 'blue', label: 'Blue', hex: 'rgba(51, 126, 169, 0.38)' },
  { id: 'purple', label: 'Purple', hex: 'rgba(144, 101, 176, 0.38)' },
  { id: 'pink', label: 'Pink', hex: 'rgba(193, 76, 138, 0.38)' },
  { id: 'red', label: 'Red', hex: 'rgba(212, 76, 71, 0.38)' },
] as const;

/** A highlighted box with an icon (a line icon or an emoji), holding any blocks. */
export const Callout = Node.create({
  name: 'callout',
  group: 'block',
  content: 'block+',
  defining: true,

  addAttributes() {
    return {
      icon: {
        default: 'icon:lightbulb:yellow',
        parseHTML: (el) => el.getAttribute('data-icon') || 'icon:lightbulb:yellow',
        renderHTML: (attrs) => ({ 'data-icon': attrs.icon }),
      },
      color: {
        default: 'default',
        parseHTML: (el) => el.getAttribute('data-color') || 'default',
        renderHTML: (attrs) => (attrs.color && attrs.color !== 'default' ? { 'data-color': attrs.color } : {}),
      },
    };
  },

  parseHTML() {
    return [{ tag: 'div[data-callout]' }];
  },

  renderHTML({ HTMLAttributes }) {
    return ['div', mergeAttributes(HTMLAttributes, { 'data-callout': '', class: 'callout' }), 0];
  },

  addNodeView() {
    return ({ node, getPos, editor }) => {
      const dom = document.createElement('div');
      dom.className = 'callout';
      dom.dataset.callout = '';
      if (node.attrs.color && node.attrs.color !== 'default') dom.dataset.color = node.attrs.color;

      const icon = document.createElement('button');
      icon.className = 'callout-icon';
      icon.contentEditable = 'false';
      icon.tabIndex = -1;
      renderIcon(icon, node.attrs.icon);
      icon.dataset.tip = t('blocks.callout.changeIcon');

      const content = document.createElement('div');
      content.className = 'callout-content';
      dom.append(icon, content);

      icon.addEventListener('mousedown', (e) => e.preventDefault());
      icon.addEventListener('click', () => {
        if (!editor.isEditable) return;
        ui.pickIcon(
          icon,
          (picked) => {
            const pos = getPos();
            if (typeof pos === 'number') {
              editor.view.dispatch(editor.view.state.tr.setNodeAttribute(pos, 'icon', picked));
            }
          },
          undefined,
          node.attrs.icon,
        );
      });

      dom.addEventListener('mousedown', (e) => {
        if (!editor.isEditable) return;
        const tEl = e.target as HTMLElement;
        if (tEl === dom) {
          e.preventDefault();
          const pos = getPos();
          if (typeof pos === 'number') {
            editor.commands.setNodeSelection(pos);
            editor.commands.focus();
          }
        }
      });

      return {
        dom,
        contentDOM: content,
        update(updated) {
          if (updated.type.name !== 'callout') return false;
          if (updated.attrs.icon !== node.attrs.icon) renderIcon(icon, updated.attrs.icon);
          if (updated.attrs.color && updated.attrs.color !== 'default') dom.dataset.color = updated.attrs.color;
          else delete dom.dataset.color;
          node = updated;
          return true;
        },
        stopEvent: (e) => icon.contains(e.target as globalThis.Node),
        ignoreMutation: (m) => icon.contains(m.target),
      };
    };
  },

  addCommands() {
    return {
      setCallout:
        () =>
        ({ commands }) =>
          commands.wrapIn(this.name),
    };
  },
});
