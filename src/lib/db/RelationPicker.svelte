<script lang="ts">
  /**
   * Notion-grade Relation Picker:
   * - Top search bar ("Link or create a page...") + right-aligned "In [DB Icon] [DB Name]" pill
   * - If relation target database isn't linked yet, lets user pick target DB inline instead of "Untitled"
   * - Shows "N selected" with reorder/unlink (-) and open-page (->)
   * - Shows "Select more" below with row icon, title, subtitle preview, and "+ New <query> in <DB>"
   */
  import { untrack } from 'svelte';
  import Icon from '../components/Icon.svelte';
  import PageIcon from '../components/PageIcon.svelte';
  import { databases } from '../databases.svelte';
  import { store } from '../store.svelte';
  import { t } from '../i18n';
  import type { DbRow, Property } from '../types';

  let {
    row,
    prop,
    query: initialQuery = '',
    onchange,
    onclose,
  }: {
    row: { id: string; dbId: string; cells: Record<string, unknown> };
    prop: Property;
    query?: string;
    onchange: (ids: string[]) => void;
    onclose?: () => void;
  } = $props();

  let pickingDb = $state(false);
  const targetDbId = $derived(prop.config.database ?? '');
  const targetDb = $derived(targetDbId ? store.byId.get(targetDbId) : undefined);

  // Load the related database rows on demand.
  $effect(() => {
    if (targetDbId && !databases.ready(targetDbId)) void databases.ensure([targetDbId]);
  });

  let filter = $state(untrack(() => initialQuery));
  let searchEl = $state<HTMLInputElement>();

  $effect(() => {
    searchEl?.focus();
  });

  const liveCell = $derived(
    databases.rows[row.id] ? databases.get(databases.rows[row.id], prop) : row.cells[prop.id],
  );
  const selectedIds = $derived(Array.isArray(liveCell) ? (liveCell as string[]) : []);
  const selectedSet = $derived(new Set(selectedIds));

  // If picking target database (either unconfigured or user clicked "In <DB>")
  const allDbs = $derived(
    databases.list.filter((d) => !d.deletedAt && (!filter.trim() || d.title.toLowerCase().includes(filter.trim().toLowerCase()))),
  );

  function selectTargetDb(dbId: string) {
    databases.updateProperty(
      row.dbId,
      prop.id,
      { config: { ...prop.config, database: dbId, back: null } },
      { immediate: true },
    );
    pickingDb = false;
    filter = '';
    if (!databases.ready(dbId)) void databases.ensure([dbId]);
  }

  function rowTitle(id: string): string {
    const p = store.byId.get(id);
    if (!p) return t('common.untitled');
    return p.title || t('common.untitled');
  }

  function rowPreview(r: DbRow): string {
    if (!targetDbId) return '';
    const props = databases.props(targetDbId).filter((p) => p.type !== 'title' && p.type !== 'relation');
    for (const p of props) {
      if (['phone', 'email', 'select', 'status', 'url'].includes(p.type)) {
        const txt = databases.text(r, p);
        if (txt) return txt;
      }
    }
    return '';
  }

  const targetRows = $derived(
    targetDbId
      ? databases.rowsOf(targetDbId).filter((r) => !(targetDbId === row.dbId && r.id === row.id))
      : [],
  );

  const selectedRows = $derived.by(() => {
    const byRow = databases.rows;
    return selectedIds.map((id) => ({
      id,
      page: store.byId.get(id),
      row: byRow[id],
    }));
  });

  const availableRows = $derived.by(() => {
    const q = filter.trim().toLowerCase();
    return targetRows
      .filter((r) => !selectedSet.has(r.id))
      .filter((r) => {
        if (!q) return true;
        return rowTitle(r.id).toLowerCase().includes(q);
      })
      .slice(0, 80);
  });

  function toggleRow(id: string) {
    const has = selectedSet.has(id);
    if (has) {
      onchange(selectedIds.filter((x) => x !== id));
    } else {
      const next = prop.config.parent ? [id] : [...selectedIds, id];
      onchange(next);
    }
  }

  async function createAndLink() {
    if (!targetDbId) return;
    const title = filter.trim() || 'Untitled';
    const created = await databases.addRow(targetDbId, { title });
    if (created) {
      const next = prop.config.parent ? [created.id] : [...selectedIds, created.id];
      onchange(next);
      filter = '';
    }
  }
</script>

<div class="rel-picker">
  <div class="rel-head">
    <input
      bind:this={searchEl}
      class="rel-search"
      type="text"
      bind:value={filter}
      placeholder={pickingDb || !targetDbId ? 'Select a database...' : 'Link or create a page...'}
      onkeydown={(e) => {
        if (e.key === 'Escape') {
          onclose?.();
        } else if (e.key === 'Enter' && targetDbId && !pickingDb) {
          if (availableRows.length > 0 && filter.trim()) {
            e.preventDefault();
            toggleRow(availableRows[0].id);
          } else if (filter.trim()) {
            e.preventDefault();
            void createAndLink();
          }
        }
      }}
    />
    <button
      type="button"
      class="in-db-pill"
      onclick={() => {
        pickingDb = !pickingDb;
        filter = '';
      }}
      title="Change linked database"
    >
      <span class="in-lbl">In</span>
      {#if targetDb?.icon}
        <span class="db-ico"><PageIcon icon={targetDb.icon} /></span>
      {:else}
        <Icon name="database" size={12} />
      {/if}
      <span class="db-name">{targetDb?.title || 'Select DB'}</span>
    </button>
  </div>

  {#if pickingDb || !targetDbId}
    <div class="rel-scroll">
      <div class="section-lbl">{targetDbId ? 'Link this property to database' : 'Connect this relation to a database'}</div>
      {#each allDbs as db (db.id)}
        <button type="button" class="rel-item" class:active={db.id === targetDbId} onclick={() => selectTargetDb(db.id)}>
          <span class="item-ico">
            {#if db.icon}<PageIcon icon={db.icon} />{:else}<Icon name="database" size={14} />{/if}
          </span>
          <span class="item-title">{db.title || t('common.untitledDatabase')}</span>
          <span class="item-sub">{databases.rowCount(db.id)}</span>
        </button>
      {/each}
      {#if allDbs.length === 0}
        <div class="empty-msg">No matching database</div>
      {/if}
    </div>
  {:else}
    <div class="rel-scroll">
      {#if selectedRows.length > 0}
        <div class="section-lbl">{selectedRows.length} selected</div>
        <div class="selected-box">
          {#each selectedRows as item (item.id)}
            <div class="rel-item selected">
              <span class="grip-muted"><Icon name="grip" size={12} /></span>
              <span class="item-ico">
                {#if item.page?.icon}<PageIcon icon={item.page.icon} />{:else}<Icon name="page" size={14} />{/if}
              </span>
              <button
                type="button"
                class="item-main-btn"
                onclick={() => {
                  store.open(item.id);
                  onclose?.();
                }}
                title="Open page"
              >
                <span class="item-title">{item.page?.title || t('common.untitled')}</span>
                {#if item.row}
                  {@const sub = rowPreview(item.row)}
                  {#if sub}<span class="item-sub">{sub}</span>{/if}
                {/if}
              </button>
              <button
                type="button"
                class="unlink-btn"
                onclick={() => toggleRow(item.id)}
                title="Unlink"
                aria-label="Unlink"
              >
                <Icon name="minus" size={11} />
              </button>
            </div>
          {/each}
        </div>
        <div class="rel-sep"></div>
      {/if}

      <div class="section-lbl">
        Select more
        {#if !databases.ready(targetDbId)}
          <span class="loading-tag">Loading...</span>
        {/if}
      </div>

      {#each availableRows as r (r.id)}
        {@const p = store.byId.get(r.id)}
        {@const sub = rowPreview(r)}
        <button type="button" class="rel-item pick" onclick={() => toggleRow(r.id)}>
          <span class="item-ico">
            {#if p?.icon}<PageIcon icon={p.icon} />{:else}<Icon name="page" size={14} />{/if}
          </span>
          <span class="item-title">{p?.title || t('common.untitled')}</span>
          {#if sub}<span class="item-sub">{sub}</span>{/if}
        </button>
      {/each}

      {#if availableRows.length === 0 && databases.ready(targetDbId)}
        <div class="empty-msg">
          {filter.trim() ? 'No matching pages' : 'No more pages in ' + (targetDb?.title || 'database')}
        </div>
      {/if}
    </div>

    <div class="rel-foot">
      <button type="button" class="create-btn" onclick={() => void createAndLink()}>
        <Icon name="plus" size={13} />
        <span>
          {#if filter.trim()}
            New <strong>{filter.trim()}</strong> in {targetDb?.title || 'database'}
          {:else}
            Add new page in {targetDb?.title || 'database'}
          {/if}
        </span>
      </button>
    </div>
  {/if}
</div>

<style>
  .rel-picker {
    display: flex;
    flex-direction: column;
    width: 100%;
    min-width: 300px;
    color: var(--text);
  }
  .rel-head {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 6px 8px;
    border-bottom: 1px solid var(--hairline);
  }
  .rel-search {
    flex: 1;
    min-width: 0;
    height: 26px;
    border: none;
    background: transparent;
    color: var(--text);
    font-size: var(--fs-ui);
    outline: none;
  }
  .rel-search::placeholder {
    color: var(--text-3);
  }
  .in-db-pill {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 22px;
    max-width: 130px;
    padding: 0 7px;
    border-radius: var(--r-xs);
    background: var(--fill);
    color: var(--text-2);
    font-size: var(--fs-caption);
  }
  .in-db-pill:hover {
    background: var(--fill-2);
    color: var(--text);
  }
  .in-lbl {
    color: var(--text-3);
  }
  .db-ico {
    display: inline-flex;
    align-items: center;
    font-size: 12px;
  }
  .db-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: var(--fw-500);
  }
  .rel-scroll {
    max-height: 268px;
    overflow-y: auto;
    padding: 6px 2px;
  }
  .section-lbl {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 2px 8px 4px;
    font-size: 11px;
    font-weight: var(--fw-500);
    color: var(--text-3);
  }
  .loading-tag {
    color: var(--accent);
  }
  .selected-box {
    display: flex;
    flex-direction: column;
    gap: 1px;
    margin: 2px 4px 4px;
    padding: 3px;
    border-radius: var(--r-md);
    border: 1px solid var(--hairline);
    background: var(--bg-2);
  }
  .rel-sep {
    height: 1px;
    margin: 6px 6px;
    background: var(--hairline);
  }
  .rel-item {
    display: flex;
    align-items: center;
    gap: 7px;
    width: 100%;
    min-height: 30px;
    padding: 4px 8px;
    border-radius: var(--r-xs);
    font-size: var(--fs-body-ui);
    text-align: left;
    color: var(--text);
  }
  .rel-item.pick:hover,
  .rel-item.active,
  .rel-item.selected:hover {
    background: var(--fill);
  }
  .grip-muted {
    flex: none;
    display: inline-flex;
    color: var(--text-3);
    opacity: 0.6;
  }
  .item-ico {
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 16px;
    height: 16px;
    color: var(--text-2);
  }
  .item-main-btn {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    text-align: left;
  }
  .item-main-btn:hover .item-title {
    text-decoration: underline;
    text-decoration-color: var(--text-3);
    text-underline-offset: 2px;
  }
  .item-title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .item-sub {
    flex: none;
    max-width: 160px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 11px;
    color: var(--text-3);
  }
  .unlink-btn {
    flex: none;
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border-radius: 50%;
    border: 1px solid var(--hairline);
    color: var(--text-3);
  }
  .unlink-btn:hover {
    background: var(--fill-2);
    color: var(--text);
    border-color: var(--text-3);
  }
  .empty-msg {
    padding: 10px 8px;
    font-size: var(--fs-footnote);
    color: var(--text-3);
  }
  .rel-foot {
    padding: 6px 2px 2px;
    border-top: 1px solid var(--hairline);
  }
  .create-btn {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 6px 8px;
    border-radius: var(--r-xs);
    font-size: var(--fs-ui);
    color: var(--text-2);
    text-align: left;
  }
  .create-btn:hover {
    background: var(--fill);
    color: var(--text);
  }
</style>
