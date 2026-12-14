<script lang="ts">
  /** A row as a card (boards and galleries): picture, title, properties. */
  import PageIcon from '../components/PageIcon.svelte';
  import { untrack } from 'svelte';
  import Icon from '../components/Icon.svelte';
  import Value from './Value.svelte';
  import CellEditor from './CellEditor.svelte';
  import PropertyMenu from './PropertyMenu.svelte';
  import { databases } from '../databases.svelte';
  import { fileUrl, normalizeFileUrl } from '../api';
  import { library } from '../library.svelte';
  import { store } from '../store.svelte';
  import { ui } from '../ui.svelte';
  import { openRowPage } from './open-row';
  import { orderedViewProps, rowConditionalColor } from './conditional-color';
  import { t } from '../i18n';
  import type { DbRow, DbView, Property } from '../types';

  let {
    dbId,
    row,
    view,
    cover = 'none',
    editTitle = false,
    ondone,
  }: {
    dbId: string;
    row: DbRow;
    view: DbView;
    /** "page" (first image in it), a files property's id, or "none". */
    cover?: string;
    /** Just made: type its title right on the card. */
    editTitle?: boolean;
    ondone?: () => void;
  } = $props();

  let cellEdit = $state<{ prop: Property; el: Element } | null>(null);
  let propMenu = $state<{ prop: Property; el: Element } | null>(null);

  const page = $derived(store.byId.get(row.id));
  const titleProp = $derived(databases.props(dbId).find((p) => p.type === 'title'));
  const showCardTitle = $derived(!titleProp || !(view.config.hidden ?? []).includes(titleProp.id));
  const AUTO_SKIP = new Set(['title', 'created', 'edited', 'id', 'text']);

  /** What shows under the title: chosen properties, or the first few filled in. */
  const shown = $derived.by((): Property[] => {
    const props = orderedViewProps(databases.props(dbId), view.config.order);
    const chosen = view.config.shown;
    const filled = (p: Property) => {
      const v = databases.get(row, p);
      return !(v === null || v === '' || v === false || (Array.isArray(v) && !v.length));
    };
    if (chosen) return props.filter((p) => chosen.includes(p.id) && p.type !== 'title' && (filled(p) || p.type === 'checkbox'));
    return props.filter((p) => !AUTO_SKIP.has(p.type) && filled(p)).slice(0, 4);
  });
  const rowColor = $derived(rowConditionalColor(dbId, row, view.config.conditionalColors));

  const picture = $derived.by(() => {
    if (cover === 'none') return null;
    if (cover !== 'page') {
      const p = databases.prop(dbId, cover);
      if (p) {
        const vals = databases.get(row, p);
        const list = Array.isArray(vals) ? vals : typeof vals === 'string' ? [vals] : [];
        for (const item of list) {
          const s = String(item ?? '').trim();
          if (!s) continue;
          const f = library.byId.get(s);
          if (f && f.mime.startsWith('image/')) return fileUrl(f.stored);
          if (/^(https?:\/\/|\/api\/files\/|\/notion-icons\/|data:image\/)/.test(s)) return normalizeFileUrl(s);
        }
      }
    }
    const src = databases.cover(row);
    return src ? normalizeFileUrl(src) : null;
  });

  let input = $state<HTMLInputElement>();
  let title = $state('');
  let localEdit = $state(false);
  const isEditing = $derived(editTitle || localEdit);
  // Naming starts once the card is marked (it may already be on screen).
  $effect(() => {
    if (!isEditing || !input) return;
    title = untrack(() => page?.title ?? '');
    input.focus();
    input.select();
  });

  function commit() {
    if (!isEditing) return;
    if (title !== (page?.title ?? '')) store.update(row.id, { title: title.trim() });
    localEdit = false;
    ondone?.();
  }

  function changePhoto(anchor: Element) {
    const covProp = cover !== 'none' && cover !== 'page' ? databases.prop(dbId, cover) : undefined;
    ui.pickFile(
      anchor,
      (files) => {
        const img = files.find((f) => f.mime.startsWith('image/')) ?? files[0];
        if (!img) return;
        if (covProp && covProp.type === 'files') {
          const prev = (databases.get(row, covProp) as string[]) ?? [];
          databases.setOne(row, covProp, [img.id, ...prev.filter((x) => x !== img.id)]);
        } else {
          void databases.setCover(row.id, fileUrl(img.stored));
        }
      },
      { multiple: false },
    );
  }

  function menu(e: MouseEvent) {
    e.preventDefault();
    const anchor = e.currentTarget as Element;
    ui.openMenu({
      x: e.clientX,
      y: e.clientY,
      items: [
        { label: t('common.actions.open'), icon: 'expand', action: () => store.open(row.id) },
        { label: 'Change photo', icon: 'image', action: () => changePhoto(anchor) },
        { label: t('common.actions.duplicate'), icon: 'copy', action: () => void databases.duplicateRows([row.id]) },
        { separator: true },
        { label: t('common.actions.delete'), icon: 'trash', danger: true, action: () => void databases.deleteRows([row.id]) },
      ],
    });
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<div class="card" class:compact={view.config.cardLayout === 'compact'} data-row-color={rowColor || undefined} role="button" tabindex="0" onclick={() => !isEditing && openRowPage(row.id, view)} onkeydown={(e) => e.key === 'Enter' && !isEditing && openRowPage(row.id, view)} oncontextmenu={menu}>
  {#if picture}
    <div class="cover" class:fit={!!view.config.fitMedia}><img src={picture} alt="" loading="lazy" draggable="false" /></div>
  {/if}
  <div class="body">
    {#if isEditing}
      <input
        class="title-input"
        bind:this={input}
        bind:value={title}
        placeholder={t('dbViews.nameIt')}
        onclick={(e) => e.stopPropagation()}
        onkeydown={(e) => {
          e.stopPropagation();
          if (e.key === 'Enter' || e.key === 'Escape') commit();
        }}
        onblur={commit}
        aria-label={t('dbViews.titleField')}
      />
    {:else if showCardTitle}
      <div class="title">
        {#if page?.icon && view.config.showIcon !== false}<span class="emoji"><PageIcon icon={page.icon} /></span>{/if}
        <span class:untitled={!page?.title}>{page?.title || t('common.untitled')}</span>
      </div>
    {/if}
    {#if shown.length}
      <div class="props-wrap">
        {#each shown as p (p.id)}
          {@const canEdit = !view.config.locked && p.type !== 'formula' && p.type !== 'rollup' && p.type !== 'created' && p.type !== 'edited' && p.type !== 'id'}
          <button
            type="button"
            class="prop prop-chip-btn"
            data-tip={p.name}
            onmousedown={(e) => e.stopPropagation()}
            onclick={(e) => { e.stopPropagation(); if (canEdit) cellEdit = { prop: p, el: e.currentTarget as Element }; else propMenu = { prop: p, el: e.currentTarget as Element }; }}
            oncontextmenu={(e) => { e.preventDefault(); e.stopPropagation(); propMenu = { prop: p, el: e.currentTarget as Element }; }}
          >
            <Value {dbId} {row} prop={p} compact wrap={p.type === 'multiSelect' || p.type === 'tags'} />
          </button>
        {/each}
      </div>
    {/if}
  </div>
  <div class="card-actions">
    <button
      class="act-btn"
      tabindex="-1"
      data-tip="Rename"
      onclick={(e) => {
        e.stopPropagation();
        localEdit = true;
      }}
      aria-label="Rename"><Icon name="pencil" size={13} /></button
    >
    {#if cover !== 'none'}
      <button
        class="act-btn"
        tabindex="-1"
        data-tip="Change photo"
        onclick={(e) => {
          e.stopPropagation();
          changePhoto(e.currentTarget as Element);
        }}
        aria-label="Change photo"><Icon name="image" size={13} /></button
      >
    {/if}
    <button
      class="act-btn"
      tabindex="-1"
      data-tip={t('common.actions.more')}
      onclick={(e) => {
        e.stopPropagation();
        menu(e);
      }}
      aria-label={t('common.actions.more')}><Icon name="more" size={13} /></button
    >
  </div>
</div>

<style>
  .card {
    position: relative;
    display: flex;
    flex-direction: column;
    min-width: 0;
    border-radius: var(--r-md);
    background: var(--bg-elevated);
    box-shadow:
      0 0 0 0.5px var(--hairline),
      0 1px 2px rgba(0, 0, 0, 0.05);
    overflow: hidden;
    cursor: pointer;
    transition:
      box-shadow var(--dur) var(--ease),
      transform var(--dur) var(--ease);
  }
  .card:hover {
    box-shadow:
      0 0 0 0.5px var(--hairline),
      0 4px 14px -4px rgba(0, 0, 0, 0.16);
  }
  .card:active {
    transform: scale(0.99);
  }
  .card:focus-visible {
    outline: none;
    box-shadow: 0 0 0 2px var(--focus);
  }
  .cover {
    display: grid;
    place-items: center;
    aspect-ratio: 16 / 9;
    background: var(--bg-grouped);
    overflow: hidden;
  }
  .cover img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .cover.fit img {
    object-fit: contain;
  }
  .props-wrap {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  .card.compact .props-wrap {
    flex-direction: row;
    flex-wrap: wrap;
    gap: 4px 8px;
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px 12px 12px;
    min-width: 0;
  }
  .title {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    font-size: var(--fs-body-ui);
    font-weight: var(--fw-600);
    line-height: 1.35;
    overflow-wrap: anywhere;
  }
  .emoji {
    flex: none;
  }
  .untitled {
    color: var(--text-3);
    font-weight: var(--fw-500);
  }
  .title-input {
    width: 100%;
    height: 24px;
    border: none;
    background: none;
    font-size: var(--fs-body-ui);
    font-weight: var(--fw-600);
    color: var(--text);
    outline: none;
  }
  .prop {
    display: flex;
    min-width: 0;
    font-size: var(--fs-ui);
    color: var(--text-2);
  }
  .prop :global(.v-num) {
    text-align: left;
  }
  .card-actions {
    position: absolute;
    top: 6px;
    right: 6px;
    display: inline-flex;
    align-items: center;
    gap: 1px;
    padding: 2px;
    border-radius: 6px;
    background: var(--material-strong);
    box-shadow:
      0 0 0 0.5px var(--hairline),
      0 2px 6px rgba(0, 0, 0, 0.14);
    opacity: 0;
    transition: opacity var(--dur-fast) var(--ease);
  }
  .card:hover .card-actions,
  .card:focus-within .card-actions {
    opacity: 1;
  }
  .act-btn {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: 4px;
    color: var(--text-2);
    transition: background-color var(--dur-fast) var(--ease), color var(--dur-fast) var(--ease);
  }
  .act-btn:hover {
    background: var(--fill);
    color: var(--text);
  }
  .prop-chip-btn {
    text-align: left;
    border-radius: var(--r-xs);
    padding: 1px 3px;
    margin: -1px -3px;
    transition: background-color var(--dur-fast) var(--ease);
  }
  .prop-chip-btn:hover {
    background: var(--fill);
  }
</style>

{#if cellEdit}
  <CellEditor {dbId} {row} prop={cellEdit.prop} anchor={cellEdit.el} onclose={() => (cellEdit = null)} />
{/if}
{#if propMenu}
  <PropertyMenu {dbId} prop={propMenu.prop} {view} anchor={propMenu.el} onclose={() => (propMenu = null)} />
{/if}
