import { Node, mergeAttributes } from '@tiptap/core';
import { Plugin, PluginKey, TextSelection } from '@tiptap/pm/state';

declare module '@tiptap/core' {
  interface Commands<ReturnType> {
    columnList: {
      setColumns: (count?: number) => ReturnType;
      unwrapColumns: () => ReturnType;
    };
  }
}

/** Multi-column layout container matching Notion's column_list block. */
export const ColumnList = Node.create({
  name: 'columnList',
  group: 'block',
  content: 'column+',
  defining: true,
  isolating: false,

  parseHTML: () => [{ tag: 'div[data-columns]' }],

  renderHTML: ({ HTMLAttributes }) => [
    'div',
    mergeAttributes(HTMLAttributes, { 'data-columns': '', class: 'td-columns' }),
    0,
  ],

  addCommands() {
    return {
      setColumns:
        (count = 2) =>
        ({ state, dispatch }) => {
          const cols = Math.max(2, Math.min(5, Math.floor(count)));
          const { schema, selection } = state;
          const colType = schema.nodes.column;
          const listType = schema.nodes.columnList;
          const pType = schema.nodes.paragraph;
          if (!colType || !listType || !pType) return false;

          const $from = selection.$from;
          // Do not nest columnList inside columnList
          for (let d = $from.depth; d > 0; d--) {
            if ($from.node(d).type === listType) return false;
          }

          const topPos = $from.depth >= 1 ? $from.before(1) : selection.from;
          const topNode = $from.depth >= 1 ? $from.node(1) : null;

          const firstColContent =
            topNode && topNode.type !== listType && topNode.textContent.trim().length > 0
              ? [topNode]
              : [pType.create()];

          const columns = [colType.create({ ratio: 1 }, firstColContent)];
          for (let i = 1; i < cols; i++) {
            columns.push(colType.create({ ratio: 1 }, [pType.create()]));
          }
          const newList = listType.create(null, columns);

          if (!dispatch) return true;
          let tr = state.tr;
          if (topNode) {
            tr = tr.replaceWith(topPos, topPos + topNode.nodeSize, newList);
            // Place caret inside the first column (or second column if first already had content)
            const targetPos =
              firstColContent[0] === topNode
                ? topPos + 1 + columns[0].nodeSize + 2
                : topPos + 3;
            tr = tr.setSelection(TextSelection.near(tr.doc.resolve(Math.min(targetPos, tr.doc.content.size))));
          } else {
            tr = tr.replaceSelectionWith(newList);
          }
          dispatch(tr.scrollIntoView());
          return true;
        },

      unwrapColumns:
        () =>
        ({ state, dispatch }) => {
          const { selection, schema } = state;
          const listType = schema.nodes.columnList;
          const $from = selection.$from;
          let listDepth = -1;
          for (let d = $from.depth; d > 0; d--) {
            if ($from.node(d).type === listType) {
              listDepth = d;
              break;
            }
          }
          if (listDepth < 0) return false;
          if (!dispatch) return true;

          const listPos = $from.before(listDepth);
          const listNode = $from.node(listDepth);
          const extracted: import('@tiptap/pm/model').Node[] = [];
          listNode.forEach((col) => {
            col.forEach((child) => extracted.push(child));
          });
          if (extracted.length === 0 && schema.nodes.paragraph) {
            extracted.push(schema.nodes.paragraph.create());
          }
          const tr = state.tr.replaceWith(listPos, listPos + listNode.nodeSize, extracted);
          tr.setSelection(TextSelection.near(tr.doc.resolve(Math.min(listPos + 1, tr.doc.content.size))));
          dispatch(tr.scrollIntoView());
          return true;
        },
    };
  },

  addKeyboardShortcuts() {
    return {
      Backspace: ({ editor }) => {
        const { state } = editor;
        const { $from, empty } = state.selection;
        if (!empty || $from.parentOffset !== 0) return false;

        // Check if cursor is at the very start of an empty single-paragraph column
        let colDepth = -1;
        let listDepth = -1;
        for (let d = $from.depth; d > 0; d--) {
          const name = $from.node(d).type.name;
          if (name === 'column' && colDepth < 0) colDepth = d;
          if (name === 'columnList' && listDepth < 0) {
            listDepth = d;
            break;
          }
        }
        if (colDepth < 0 || listDepth < 0) return false;

        const colNode = $from.node(colDepth);
        const isFirstChild = $from.index(colDepth) === 0;
        if (!isFirstChild) return false;

        const isEmptySinglePara =
          colNode.childCount === 1 &&
          colNode.firstChild?.type.name === 'paragraph' &&
          colNode.firstChild.content.size === 0;

        if (!isEmptySinglePara) return false;

        const colPos = $from.before(colDepth);
        const colIdx = $from.index(listDepth);
        const listNode = $from.node(listDepth);
        const listPos = $from.before(listDepth);

        if (listNode.childCount <= 2) {
          // Removing this empty column leaves 1 column -> unwrap remaining column into parent
          const remaining: import('@tiptap/pm/model').Node[] = [];
          listNode.forEach((col, _off, idx) => {
            if (idx !== colIdx) col.forEach((ch) => remaining.push(ch));
          });
          if (remaining.length === 0 && state.schema.nodes.paragraph) {
            remaining.push(state.schema.nodes.paragraph.create());
          }
          const tr = state.tr.replaceWith(listPos, listPos + listNode.nodeSize, remaining);
          tr.setSelection(TextSelection.near(tr.doc.resolve(Math.min(listPos + 1, tr.doc.content.size))));
          editor.view.dispatch(tr);
          return true;
        }

        // Remove just this empty column and place caret in previous/next column
        const tr = state.tr.delete(colPos, colPos + colNode.nodeSize);
        const target = Math.max(listPos + 1, colPos - 1);
        tr.setSelection(TextSelection.near(tr.doc.resolve(Math.min(target, tr.doc.content.size)), -1));
        editor.view.dispatch(tr);
        return true;
      },
    };
  },

  addProseMirrorPlugins() {
    return [
      new Plugin({
        key: new PluginKey('columnListCleanup'),
        appendTransaction(transactions, _oldState, newState) {
          if (!transactions.some((tr) => tr.docChanged)) return null;
          const listType = newState.schema.nodes.columnList;
          if (!listType) return null;

          // Collect single-column columnLists to unwrap (reverse order so positions stay valid)
          const toUnwrap: { pos: number; size: number; children: import('@tiptap/pm/model').Node[] }[] = [];
          newState.doc.descendants((node, pos) => {
            if (node.type === listType) {
              if (node.childCount <= 1) {
                const children: import('@tiptap/pm/model').Node[] = [];
                node.forEach((col) => col.forEach((ch) => children.push(ch)));
                toUnwrap.push({ pos, size: node.nodeSize, children });
              }
              return false;
            }
            return true;
          });

          if (toUnwrap.length === 0) return null;
          const tr = newState.tr;
          for (let i = toUnwrap.length - 1; i >= 0; i--) {
            const { pos, size, children } = toUnwrap[i];
            if (children.length > 0) {
              tr.replaceWith(pos, pos + size, children);
            } else {
              tr.delete(pos, pos + size);
            }
          }
          return tr;
        },
      }),
    ];
  },
});

/** Single column inside ColumnList matching Notion's column block, with interactive resize gutter. */
export const Column = Node.create({
  name: 'column',
  content: 'block+',
  defining: true,
  isolating: true,

  addAttributes() {
    return {
      ratio: {
        default: 1,
        parseHTML: (el) => {
          const r = Number(el.getAttribute('data-ratio') || 1);
          return Number.isFinite(r) && r > 0 ? r : 1;
        },
        renderHTML: (attrs) => {
          const r = Number(attrs.ratio) || 1;
          return {
            'data-ratio': String(r),
            style: `flex: ${r} 1 0%`,
          };
        },
      },
    };
  },

  parseHTML: () => [{ tag: 'div[data-column]' }],

  renderHTML: ({ HTMLAttributes }) => [
    'div',
    mergeAttributes(HTMLAttributes, { 'data-column': '', class: 'td-column' }),
    0,
  ],

  addNodeView() {
    return ({ node: initialNode, view, getPos }) => {
      let currentNode = initialNode;

      const dom = document.createElement('div');
      dom.className = 'td-column';
      dom.setAttribute('data-column', '');

      const applyRatio = (ratio: number) => {
        const r = Number.isFinite(ratio) && ratio > 0 ? ratio : 1;
        dom.setAttribute('data-ratio', String(r));
        dom.style.flex = `${r} 1 0%`;
      };
      applyRatio(Number(currentNode.attrs.ratio) || 1);

      const contentDOM = document.createElement('div');
      contentDOM.className = 'td-column-content';

      const gutter = document.createElement('div');
      gutter.className = 'td-col-gutter';
      gutter.contentEditable = 'false';
      gutter.title = 'Drag to resize columns · Double-click to equalize';
      const bar = document.createElement('div');
      bar.className = 'td-col-bar';
      gutter.appendChild(bar);

      dom.append(contentDOM, gutter);

      // Double-click gutter -> equalize all columns in this ColumnList
      gutter.addEventListener('dblclick', (e) => {
        e.preventDefault();
        e.stopPropagation();
        if (!view.editable) return;
        const pos = typeof getPos === 'function' ? getPos() : undefined;
        if (pos == null) return;
        const $pos = view.state.doc.resolve(pos);
        const parent = $pos.parent;
        if (parent.type.name !== 'columnList') return;
        const listStart = $pos.start();
        let tr = view.state.tr;
        let offset = 0;
        parent.forEach((col) => {
          tr = tr.setNodeMarkup(listStart + offset, undefined, { ...col.attrs, ratio: 1 });
          offset += col.nodeSize;
        });
        view.dispatch(tr);
      });

      // Drag gutter -> Notion-style live column resize between this column and its right sibling
      gutter.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || !view.editable) return;
        const nextColEl = dom.nextElementSibling as HTMLElement | null;
        const listEl = dom.parentElement as HTMLElement | null;
        if (!nextColEl || !nextColEl.hasAttribute('data-column') || !listEl) return;

        const pos = typeof getPos === 'function' ? getPos() : undefined;
        if (pos == null) return;
        const $pos = view.state.doc.resolve(pos);
        const parent = $pos.parent;
        if (parent.type.name !== 'columnList') return;
        const idx = $pos.index();
        if (idx >= parent.childCount - 1) return;

        e.preventDefault();
        e.stopPropagation();

        const leftNode = parent.child(idx);
        const rightNode = parent.child(idx + 1);
        const leftRatio0 = Number(leftNode.attrs.ratio) || 1;
        const rightRatio0 = Number(rightNode.attrs.ratio) || 1;
        const pairRatio = leftRatio0 + rightRatio0;

        const leftRect = dom.getBoundingClientRect();
        const rightRect = nextColEl.getBoundingClientRect();
        const pairWidth = Math.max(120, leftRect.width + rightRect.width);
        const startX = e.clientX;
        const minFrac = Math.min(0.35, 80 / pairWidth);

        let curLeftRatio = leftRatio0;
        let curRightRatio = rightRatio0;

        listEl.classList.add('resizing');
        gutter.classList.add('active');
        document.body.style.cursor = 'col-resize';

        const onMove = (ev: PointerEvent) => {
          const dx = ev.clientX - startX;
          const newLeftPx = leftRect.width + dx;
          const frac = Math.max(minFrac, Math.min(1 - minFrac, newLeftPx / pairWidth));
          curLeftRatio = Math.round(pairRatio * frac * 1000) / 1000;
          curRightRatio = Math.round((pairRatio - curLeftRatio) * 1000) / 1000;
          dom.style.flex = `${curLeftRatio} 1 0%`;
          nextColEl.style.flex = `${curRightRatio} 1 0%`;
        };

        const onUp = () => {
          window.removeEventListener('pointermove', onMove);
          window.removeEventListener('pointerup', onUp);
          listEl.classList.remove('resizing');
          gutter.classList.remove('active');
          document.body.style.cursor = '';

          const curPos = typeof getPos === 'function' ? getPos() : undefined;
          if (curPos == null) return;
          const $cur = view.state.doc.resolve(curPos);
          const curParent = $cur.parent;
          if (curParent.type.name !== 'columnList') return;
          const curIdx = $cur.index();
          if (curIdx >= curParent.childCount - 1) return;

          const leftPos = curPos;
          const leftN = curParent.child(curIdx);
          const rightPos = leftPos + leftN.nodeSize;
          const rightN = curParent.child(curIdx + 1);

          const tr = view.state.tr
            .setNodeMarkup(leftPos, undefined, { ...leftN.attrs, ratio: curLeftRatio })
            .setNodeMarkup(rightPos, undefined, { ...rightN.attrs, ratio: curRightRatio });
          view.dispatch(tr);
        };

        window.addEventListener('pointermove', onMove);
        window.addEventListener('pointerup', onUp);
      });

      return {
        dom,
        contentDOM,
        update(updatedNode) {
          if (updatedNode.type.name !== 'column') return false;
          currentNode = updatedNode;
          applyRatio(Number(updatedNode.attrs.ratio) || 1);
          return true;
        },
        stopEvent(e) {
          return gutter.contains(e.target as globalThis.Node);
        },
        ignoreMutation(m) {
          return m.target === gutter || gutter.contains(m.target);
        },
      };
    };
  },
});
