/**
 * Notion-style block gutter + drag-and-drop (including drag-to-columns):
 * - Hovering any block (including blocks inside columns) shows "+" and grip.
 * - Dragging a block onto the left/right edge of another block shows a vertical
 *   blue bar and creates/joins a Notion column_list.
 * - Dragging onto the top/bottom shows a horizontal blue bar and reorders cleanly.
 */

import { Extension, type Editor } from '@tiptap/core';
import type { Node as PMNode } from '@tiptap/pm/model';
import { NodeSelection, Plugin, PluginKey } from '@tiptap/pm/state';
import type { EditorView } from '@tiptap/pm/view';
import { t } from '../i18n';

export interface BlockTarget {
  pos: number;
  node: PMNode;
  dom: HTMLElement;
}

export interface BlockHandleOptions {
  onMenu: (target: BlockTarget, anchor: HTMLElement) => void;
}

type DropZone = {
  target: BlockTarget;
  side: 'top' | 'bottom' | 'left' | 'right';
  /** Column index & columnList pos if target is inside a columnList */
  columnListPos?: number;
  columnIndex?: number;
};

const LIST_TAGS = new Set(['UL', 'OL']);
const ITEM_TYPES = new Set(['listItem', 'taskItem']);

const SVG_PLUS =
  '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M5 12h14"/><path d="M12 5v14"/></svg>';
const SVG_GRIP =
  '<svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor"><circle cx="9" cy="5.5" r="1.6"/><circle cx="9" cy="12" r="1.6"/><circle cx="9" cy="18.5" r="1.6"/><circle cx="15" cy="5.5" r="1.6"/><circle cx="15" cy="12" r="1.6"/><circle cx="15" cy="18.5" r="1.6"/></svg>';

class HandleView {
  root: HTMLDivElement;
  grip: HTMLButtonElement;
  indicator: HTMLDivElement;
  target: BlockTarget | null = null;
  dragSource: BlockTarget | null = null;
  dropZone: DropZone | null = null;
  host: HTMLElement;
  frame = 0;

  constructor(
    private view: EditorView,
    private editor: Editor,
    private options: BlockHandleOptions,
  ) {
    this.host = view.dom.parentElement as HTMLElement;

    this.root = document.createElement('div');
    this.root.className = 'block-handle';
    this.root.contentEditable = 'false';

    const plus = document.createElement('button');
    plus.className = 'block-handle-btn';
    plus.dataset.tip = t('editor.blockHandle.add');
    plus.innerHTML = SVG_PLUS;
    plus.addEventListener('mousedown', (e) => e.preventDefault());
    plus.addEventListener('click', () => this.insertBelow());

    this.grip = document.createElement('button');
    this.grip.className = 'block-handle-btn grip';
    this.grip.dataset.tip = t('editor.blockHandle.drag');
    this.grip.dataset.tipKey = t('editor.blockHandle.options');
    this.grip.innerHTML = SVG_GRIP;
    this.grip.draggable = true;
    this.grip.addEventListener('mousedown', (e) => e.stopPropagation());
    this.grip.addEventListener('click', () => {
      if (this.target) this.options.onMenu(this.target, this.grip);
    });
    this.grip.addEventListener('dragstart', this.onDragStart);
    this.grip.addEventListener('dragend', this.onDragEnd);

    this.root.append(plus, this.grip);
    this.host.appendChild(this.root);

    this.indicator = document.createElement('div');
    this.indicator.className = 'td-drop-indicator';
    this.indicator.contentEditable = 'false';
    this.host.appendChild(this.indicator);

    this.host.addEventListener('mousemove', this.onMouseMove);
    this.host.addEventListener('mouseleave', this.onMouseLeave);
    this.host.addEventListener('dragover', this.onDragOver);
    this.host.addEventListener('drop', this.onDrop);
    view.dom.addEventListener('keydown', this.hide);
  }

  onMouseMove = (e: MouseEvent) => {
    if (!this.editor.isEditable || this.view.dragging || this.dragSource) return;
    if (this.root.contains(e.target as Node)) return;
    const { clientX: x, clientY: y } = e;

    // Sticky hover corridor: keep handle locked while moving mouse left from target into the "+" / grip buttons
    if (this.target && this.root.classList.contains('visible')) {
      const hr = this.root.getBoundingClientRect();
      const tr = this.target.dom.getBoundingClientRect();
      const inCorridorX = x >= hr.left - 8 && x <= tr.left + 8;
      const inCorridorY = y >= hr.top - 8 && y <= hr.bottom + 8;
      if (inCorridorX && inCorridorY) return;
    }

    cancelAnimationFrame(this.frame);
    this.frame = requestAnimationFrame(() => {
      const hit = this.findTarget(x, y);
      if (!hit) return this.hide();
      if (this.target?.dom === hit.dom && this.target.pos === hit.pos && this.root.classList.contains('visible')) return;
      this.show(hit, x);
    });
  };

  onMouseLeave = (e: MouseEvent) => {
    if (this.root.contains(e.relatedTarget as Node)) return;
    this.hide();
  };

  hide = () => {
    cancelAnimationFrame(this.frame);
    this.root.classList.remove('visible');
  };

  hideIndicator = () => {
    this.dropZone = null;
    this.indicator.classList.remove('visible', 'vertical', 'horizontal');
  };

  show(target: BlockTarget, _x: number) {
    this.target = target;
    const hostRect = this.host.getBoundingClientRect();
    const rect = target.dom.getBoundingClientRect();

    let lineEl: HTMLElement = target.dom;
    if (ITEM_TYPES.has(target.node.type.name)) {
      lineEl = (target.dom.querySelector(':scope > p, :scope > div > p, :scope > h1, :scope > h2, :scope > h3, :scope > h4, :scope > h5') as HTMLElement) ?? target.dom;
    } else if (target.node.type.name === 'callout') {
      lineEl = (target.dom.querySelector(':scope > .callout-icon') as HTMLElement) ?? target.dom;
    } else if (target.node.type.name === 'details') {
      lineEl = (target.dom.querySelector(':scope > div > summary, :scope > summary') as HTMLElement) ?? target.dom;
    } else if (target.node.type.name === 'blockquote') {
      lineEl = (target.dom.querySelector(':scope > p, :scope > h1, :scope > h2, :scope > h3, :scope > h4, :scope > h5') as HTMLElement) ?? target.dom;
    }
    const lineRect = lineEl.getBoundingClientRect();
    const style = getComputedStyle(lineEl);
    const lineHeight = parseFloat(style.lineHeight) || parseFloat(style.fontSize) * 1.5 || 24;
    const padTop = parseFloat(style.paddingTop) || 0;
    const firstLine = target.node.isTextblock || lineEl !== target.dom ? Math.min(lineHeight, lineRect.height) : Math.min(24, rect.height);
    const optical = target.node.isTextblock ? (parseFloat(style.fontSize) || 16) * 0.094 : 0;
    let centerY =
      target.node.type.name === 'callout'
        ? lineRect.top + lineRect.height / 2
        : (lineEl !== target.dom || target.node.isTextblock ? lineRect.top + padTop : rect.top) + firstLine / 2 + optical;
    // Keep the handle reachable near the top of the viewport for tall blocks (e.g. callouts wrapping a database).
    if (rect.top < 56 && rect.bottom > 80) {
      centerY = Math.max(56, Math.min(rect.bottom - 18, centerY));
    }

    const zoom = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--app-zoom')) || 1;
    const top = (centerY - hostRect.top) / zoom - 12;
    const edge = target.node.type.name === 'listItem' ? (target.dom.firstElementChild?.getBoundingClientRect().left ?? rect.left) : rect.left;
    const left = (edge - hostRect.left) / zoom - 44 - (ITEM_TYPES.has(target.node.type.name) ? 18 : 0);
    this.root.style.transform = `translate(${Math.round(left)}px, ${Math.round(top)}px)`;
    this.root.classList.add('visible');
  }

  /** The block under (x, y), descending accurately into columns, callouts, toggles and lists. */
  findTarget(x: number, y: number): BlockTarget | null {
    let el = hitChild(this.view.dom, y);
    if (!el) return null;

    // Descend into columnList -> exact column covering x -> child block
    if (el.hasAttribute('data-columns')) {
      const cols = Array.from(el.children).filter(
        (c): c is HTMLElement => c instanceof HTMLElement && c.hasAttribute('data-column'),
      );
      let matchedCol: HTMLElement | null = null;
      for (const c of cols) {
        const inner = (c.querySelector(':scope > .td-column-content') as HTMLElement | null) ?? c;
        const ir = inner.getBoundingClientRect();
        // Match exact column content (plus small 12px left margin for handle approach)
        if (x >= ir.left - 12 && x <= ir.right + 8) {
          matchedCol = c;
          break;
        }
      }
      if (!matchedCol && cols.length) {
        matchedCol = cols.reduce((best, c) => {
          const br = best.getBoundingClientRect();
          const cr = c.getBoundingClientRect();
          const bd = Math.abs(x - (br.left + br.right) / 2);
          const cd = Math.abs(x - (cr.left + cr.right) / 2);
          return cd < bd ? c : best;
        });
      }
      if (matchedCol) {
        const innerContainer = (matchedCol.querySelector(':scope > .td-column-content') as HTMLElement | null) ?? matchedCol;
        const innerHit = hitChild(innerContainer, y);
        if (innerHit) el = innerHit;
      }
    }

    // If inside a callout, hovering its left icon/padding targets the callout itself;
    // hovering its inner content targets the inner block cleanly.
    if (el.classList.contains('callout')) {
      const r = el.getBoundingClientRect();
      const content = el.querySelector(':scope > .callout-content') as HTMLElement | null;
      if (content && x > r.left + 44) {
        const innerHit = hitChild(content, y);
        if (innerHit) el = innerHit;
      }
    }

    // Descend into open toggle (`details`) blocks when pointer is below the summary line
    if (el.tagName === 'DETAILS' || el.hasAttribute('data-details') || el.classList.contains('details')) {
      const summary = el.querySelector(':scope > summary, :scope > div > summary') as HTMLElement | null;
      const sr = summary?.getBoundingClientRect();
      const content = el.querySelector(':scope > [data-type="detailsContent"], :scope > div > [data-type="detailsContent"], :scope > .details-content') as HTMLElement | null;
      if (content && (!sr || y > sr.bottom + 2)) {
        const innerHit = hitChild(content, y);
        if (innerHit) el = innerHit;
      }
    }

    while (el && LIST_TAGS.has(el.tagName)) {
      const li = hitChild(el, y);
      if (!li) break;
      const nested = Array.from(li.querySelectorAll<HTMLElement>(':scope > ul, :scope > ol, :scope > div > ul, :scope > div > ol')).find((list) => {
        const r = list.getBoundingClientRect();
        return y >= r.top && y <= r.bottom;
      });
      el = nested ?? li;
      if (!nested) break;
    }
    return el ? this.resolve(el) : null;
  }

  resolve(el: HTMLElement): BlockTarget | null {
    const view = this.view;
    let inner: number;
    try {
      inner = view.posAtDOM(el, 0);
    } catch {
      return null;
    }
    const doc = view.state.doc;
    for (const candidate of [inner - 1, inner]) {
      if (candidate < 0 || candidate > doc.content.size) continue;
      const node = doc.nodeAt(candidate);
      if (node && view.nodeDOM(candidate) === el) return { pos: candidate, node, dom: el };
    }
    const $pos = doc.resolve(Math.min(inner, doc.content.size));
    for (let d = $pos.depth; d > 0; d--) {
      const before = $pos.before(d);
      if (view.nodeDOM(before) === el) return { pos: before, node: $pos.node(d), dom: el };
    }
    return null;
  }

  insertBelow() {
    const target = this.target;
    if (!target) return;
    const { node, pos } = target;
    const chain = this.editor.chain().focus();
    if (node.type.name === 'paragraph' && node.content.size === 0) {
      chain.setTextSelection(pos + 1).insertContent('/').run();
    } else if (ITEM_TYPES.has(node.type.name)) {
      const at = pos + node.nodeSize;
      chain
        .insertContentAt(at, { type: node.type.name, content: [{ type: 'paragraph', content: [{ type: 'text', text: '/' }] }] })
        .setTextSelection(at + 3)
        .run();
    } else {
      const at = pos + node.nodeSize;
      chain
        .insertContentAt(at, { type: 'paragraph', content: [{ type: 'text', text: '/' }] })
        .setTextSelection(at + 2)
        .run();
    }
    this.hide();
  }

  onDragStart = (e: DragEvent) => {
    const target = this.target;
    if (!target || !e.dataTransfer) return;
    this.dragSource = target;
    const { view } = this;
    const selection = NodeSelection.create(view.state.doc, target.pos);
    view.dispatch(view.state.tr.setSelection(selection));
    const slice = selection.content();
    const { dom, text } = view.serializeForClipboard(slice);
    e.dataTransfer.clearData();
    e.dataTransfer.setData('text/html', dom.innerHTML);
    e.dataTransfer.setData('text/plain', text);
    e.dataTransfer.setData('application/x-td-block', String(target.pos));
    e.dataTransfer.effectAllowed = 'copyMove';
    e.dataTransfer.setDragImage(target.dom, 0, 0);
    view.dragging = { slice, move: true };
    this.root.classList.add('dragging');
  };

  onDragOver = (e: DragEvent) => {
    if (!this.dragSource || !this.editor.isEditable) return;
    const hit = this.findTarget(e.clientX, e.clientY);
    if (!hit || hit.pos === this.dragSource.pos) {
      this.hideIndicator();
      return;
    }
    const draggingColumns = this.dragSource.node.type.name === 'columnList';
    const srcStart = this.dragSource.pos;
    const srcEnd = srcStart + this.dragSource.node.nodeSize;
    // A columnList may move vertically as one block, never inside itself or into a column.
    if (draggingColumns && hit.pos > srcStart && hit.pos < srcEnd) {
      this.hideIndicator();
      return;
    }

    const hostRect = this.host.getBoundingClientRect();
    const rect = hit.dom.getBoundingClientRect();
    const $hit = this.view.state.doc.resolve(hit.pos);
    let columnListPos: number | undefined;
    let columnIndex: number | undefined;
    for (let d = $hit.depth; d > 0; d--) {
      if ($hit.node(d).type.name === 'columnList') {
        columnListPos = $hit.before(d);
        columnIndex = $hit.index(d);
        break;
      }
    }
    if (draggingColumns && columnListPos !== undefined) {
      this.hideIndicator();
      return;
    }

    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'move';

    // Check left/right edge zone for Notion-style column creation / insertion
    const edgeWidth = Math.min(48, Math.max(24, rect.width * 0.16));
    const canColumn = !draggingColumns && hit.node.type.name !== 'columnList' && !ITEM_TYPES.has(hit.node.type.name);
    let side: DropZone['side'];
    if (canColumn && e.clientX <= rect.left + edgeWidth) {
      side = 'left';
    } else if (canColumn && e.clientX >= rect.right - edgeWidth) {
      side = 'right';
    } else if (e.clientY < rect.top + rect.height / 2) {
      side = 'top';
    } else {
      side = 'bottom';
    }

    this.dropZone = { target: hit, side, columnListPos, columnIndex };

    const zoom = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--app-zoom')) || 1;
    this.indicator.classList.remove('vertical', 'horizontal');
    if (side === 'left' || side === 'right') {
      const colDom = hit.dom.closest('[data-column]') as HTMLElement | null;
      const barRect = colDom ? colDom.getBoundingClientRect() : rect;
      const x = (side === 'left' ? barRect.left - hostRect.left : barRect.right - hostRect.left) / zoom + (side === 'left' ? -4 : 0);
      const y = (barRect.top - hostRect.top) / zoom;
      this.indicator.classList.add('visible', 'vertical');
      this.indicator.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
      this.indicator.style.width = '4px';
      this.indicator.style.height = `${Math.max(24, Math.round(barRect.height / zoom))}px`;
    } else {
      const x = (rect.left - hostRect.left) / zoom;
      const y = ((side === 'top' ? rect.top - 2 : rect.bottom + 1) - hostRect.top) / zoom;
      this.indicator.classList.add('visible', 'horizontal');
      this.indicator.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
      this.indicator.style.width = `${Math.max(40, Math.round(rect.width / zoom))}px`;
      this.indicator.style.height = '3px';
    }
  };

  onDrop = (e: DragEvent) => {
    if (!this.dragSource || !this.dropZone) return;
    e.preventDefault();
    e.stopPropagation();

    const source = this.dragSource;
    const zone = this.dropZone;
    this.dragSource = null;
    this.hideIndicator();
    this.view.dragging = null;

    const { state } = this.view;
    const { schema } = state;
    const colType = schema.nodes.column;
    const listType = schema.nodes.columnList;

    const srcNode = state.doc.nodeAt(source.pos);
    const tgtNode = state.doc.nodeAt(zone.target.pos);
    if (!srcNode || !tgtNode) return;
    if (source.pos === zone.target.pos) return;

    const srcFrom = source.pos;
    const srcTo = srcFrom + srcNode.nodeSize;

    // Helper: delete source node (and remove its parent column if that column becomes empty)
    const deleteSource = (tr: import('@tiptap/pm/state').Transaction, mappedFrom: number, mappedTo: number) => {
      const $s = tr.doc.resolve(mappedFrom);
      if ($s.parent.type.name === 'column' && $s.parent.childCount === 1) {
        const colPos = $s.before($s.depth);
        const colNode = $s.parent;
        tr.delete(colPos, colPos + colNode.nodeSize);
      } else {
        tr.delete(mappedFrom, mappedTo);
      }
    };

    let tr = state.tr;

    if ((zone.side === 'left' || zone.side === 'right') && colType && listType) {
      if (zone.columnListPos != null && zone.columnIndex != null) {
        // Target is already inside a columnList -> insert a new column before/after target's column
        const listNode = state.doc.nodeAt(zone.columnListPos);
        if (!listNode) return;
        let insertColPos = zone.columnListPos + 1;
        for (let i = 0; i < zone.columnIndex; i++) {
          insertColPos += listNode.child(i).nodeSize;
        }
        if (zone.side === 'right') {
          insertColPos += listNode.child(zone.columnIndex).nodeSize;
        }
        const newCol = colType.create({ ratio: 1 }, [srcNode]);
        if (srcFrom < insertColPos) {
          tr.insert(insertColPos, newCol);
          deleteSource(tr, srcFrom, srcTo);
        } else {
          deleteSource(tr, srcFrom, srcTo);
          const mappedInsert = tr.mapping.map(insertColPos);
          tr.insert(mappedInsert, newCol);
        }
      } else {
        // Target is a top-level block -> wrap target + source into a new 2-column columnList
        const tgtFrom = zone.target.pos;
        const tgtTo = tgtFrom + tgtNode.nodeSize;
        const cols =
          zone.side === 'left'
            ? [colType.create({ ratio: 1 }, [srcNode]), colType.create({ ratio: 1 }, [tgtNode])]
            : [colType.create({ ratio: 1 }, [tgtNode]), colType.create({ ratio: 1 }, [srcNode])];
        const newList = listType.create(null, cols);

        if (srcFrom < tgtFrom) {
          tr.replaceWith(tgtFrom, tgtTo, newList);
          deleteSource(tr, srcFrom, srcTo);
        } else {
          deleteSource(tr, srcFrom, srcTo);
          const mFrom = tr.mapping.map(tgtFrom);
          const mTo = tr.mapping.map(tgtTo);
          tr.replaceWith(mFrom, mTo, newList);
        }
      }
    } else {
      // Top or Bottom drop -> move block above/below target
      const insertPos = zone.side === 'top' ? zone.target.pos : zone.target.pos + tgtNode.nodeSize;
      if (srcFrom < insertPos) {
        tr.insert(insertPos, srcNode);
        deleteSource(tr, srcFrom, srcTo);
      } else {
        deleteSource(tr, srcFrom, srcTo);
        const mappedInsert = tr.mapping.map(insertPos);
        tr.insert(mappedInsert, srcNode);
      }
    }

    this.view.dispatch(tr.scrollIntoView());
  };

  onDragEnd = () => {
    this.root.classList.remove('dragging');
    this.dragSource = null;
    this.hideIndicator();
    this.hide();
    setTimeout(() => {
      if (this.view.dragging) this.view.dragging = null;
    }, 50);
  };

  destroy() {
    cancelAnimationFrame(this.frame);
    this.host.removeEventListener('mousemove', this.onMouseMove);
    this.host.removeEventListener('mouseleave', this.onMouseLeave);
    this.host.removeEventListener('dragover', this.onDragOver);
    this.host.removeEventListener('drop', this.onDrop);
    this.view.dom.removeEventListener('keydown', this.hide);
    this.root.remove();
    this.indicator.remove();
  }
}

/** The child of `parent` whose vertical extent best covers y (exact match first). */
function hitChild(parent: HTMLElement, y: number): HTMLElement | null {
  let closest: HTMLElement | null = null;
  let closestDist = Infinity;
  for (const child of Array.from(parent.children)) {
    if (!(child instanceof HTMLElement)) continue;
    if (child.classList.contains('ProseMirror-widget') || child.classList.contains('ProseMirror-gapcursor')) continue;
    if (child.tagName === 'BR') continue;
    const r = child.getBoundingClientRect();
    if (r.height === 0) continue;
    if (y >= r.top && y <= r.bottom) return child;
    const dist = y < r.top ? r.top - y : y - r.bottom;
    if (dist < closestDist) {
      closestDist = dist;
      closest = child;
    }
  }
  return closestDist <= 14 ? closest : null;
}

export const BlockHandle = Extension.create<BlockHandleOptions>({
  name: 'blockHandle',
  addOptions() {
    return { onMenu: () => {} };
  },
  addProseMirrorPlugins() {
    const editor = this.editor;
    const options = this.options;
    return [
      new Plugin({
        key: new PluginKey('blockHandle'),
        view: (view) => new HandleView(view, editor, options),
      }),
    ];
  },
});
