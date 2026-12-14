<script lang="ts">
  /**
   * Notion-grade database row properties:
   * - Supports Simple & Tabbed PageLayout structures
   * - Heading pinned properties bar (up to 4 horizontal pills)
   * - Drag-and-drop + menu reordering of properties (persisted in SQLite)
   * - Per-property visibility: Always show / Hide when empty / Always hide
   * - Rich Relations group horizontal cards with configurable preview properties + Link existing / Add new
   * - Tabbed switcher (Content vs Relation tabs)
   */
  import Icon from '../components/Icon.svelte';
  import PageIcon from '../components/PageIcon.svelte';
  import Value from './Value.svelte';
  import CellEditor from './CellEditor.svelte';
  import PropertyMenu from './PropertyMenu.svelte';
  import Popover from './Popover.svelte';
  import RelationPicker from './RelationPicker.svelte';
  import { databases } from '../databases.svelte';
  import { store } from '../store.svelte';
  import { ui } from '../ui.svelte';
  import { typeInfo } from './schema';
  import { t } from '../i18n';
  import type { DbRow, PageLayoutConfig, PropVisibility, Property } from '../types';

  let {
    rowId,
    activeTab = $bindable('content'),
    showSideToggle = false,
    sideOpen = false,
    onToggleSide,
  }: {
    rowId: string;
    activeTab?: string;
    showSideToggle?: boolean;
    sideOpen?: boolean;
    onToggleSide?: () => void;
  } = $props();

  const row = $derived(databases.rows[rowId]);
  const dbId = $derived(row?.dbId ?? '');
  const schema = $derived(dbId ? databases.schemas[dbId] : undefined);
  const layout: PageLayoutConfig = $derived(schema?.pageLayout ?? {});
  const structure = $derived(layout.structure ?? 'simple');
  const showIcons = $derived(layout.showIcons !== false);
  const showLabels = $derived(layout.showLabels !== false);

  const rowProps = $derived(databases.props(dbId).filter((p) => p.type !== 'title'));
  const pinnedSet = $derived(new Set(layout.pinned ?? []));
  const relGroupSet = $derived(new Set(layout.relationGroup ?? []));
  const relCompactSet = $derived(new Set(layout.relationCompact ?? []));
  const panelSet = $derived(new Set(layout.panel ?? []));

  const pinnedProps = $derived(
    (layout.pinned ?? []).map((id) => rowProps.find((p) => p.id === id)).filter((p): p is Property => !!p),
  );
  const relGroupProps = $derived(
    (layout.relationGroup ?? []).map((id) => rowProps.find((p) => p.id === id)).filter((p): p is Property => !!p),
  );
  const relCompactProps = $derived(
    (layout.relationCompact ?? []).map((id) => rowProps.find((p) => p.id === id)).filter((p): p is Property => !!p),
  );

  // Main property group = everything not placed in Heading pinned, Relations group, Compact relations, or Side panel
  const mainProps = $derived(
    rowProps.filter(
      (p) => !pinnedSet.has(p.id) && !relGroupSet.has(p.id) && !relCompactSet.has(p.id) && !panelSet.has(p.id),
    ),
  );

  let showAll = $state(false);
  let showHidden = $state(false);
  let showProps = $state(true);
  let dragPropId = $state<string | null>(null);
  let dropTargetId = $state<string | null>(null);

  let editing = $state<{ prop: Property; el: Element } | null>(null);
  let menuFor = $state<{ prop: Property; el: Element; fresh?: boolean } | null>(null);
  let linkingRel = $state<{ prop: Property; el: Element } | null>(null);

  // Reset transient expansion & tab when navigating rows
  $effect(() => {
    void rowId;
    showAll = false;
    showHidden = false;
    editing = null;
    menuFor = null;
    linkingRel = null;
    activeTab = 'content';
  });

  // Auto-load target databases used in relation groups/cards so linked rows & previews resolve cleanly
  $effect(() => {
    const targets = new Set<string>();
    for (const rp of [...relGroupProps, ...relCompactProps]) {
      if (rp.config.database && !databases.ready(rp.config.database)) targets.add(rp.config.database);
    }
    if (targets.size > 0) void databases.ensure([...targets]);
  });

  function isEmpty(p: Property): boolean {
    if (!row) return true;
    if (p.type === 'button') return false;
    const raw = databases.get(row, p);
    if (p.type === 'checkbox') return raw !== true;
    return raw === null || raw === undefined || raw === '' || (Array.isArray(raw) && raw.length === 0);
  }

  function visOf(p: Property): PropVisibility {
    return layout.visibility?.[p.id] ?? 'not_empty';
  }

  const alwaysHiddenCount = $derived(mainProps.filter((p) => visOf(p) === 'hidden').length);

  const visibleMain = $derived.by(() => {
    const base = mainProps.filter((p) => {
      const v = visOf(p);
      if (v === 'hidden') return showHidden;
      if (v === 'always' || showAll) return true;
      return !isEmpty(p);
    });
    return base;
  });

  const foldedEmptyCount = $derived(
    mainProps.filter((p) => visOf(p) === 'not_empty' && isEmpty(p)).length,
  );

  function editable(p: Property): boolean {
    return p.type !== 'formula' && p.type !== 'rollup' && p.type !== 'created' && p.type !== 'edited' && p.type !== 'id' && p.type !== 'button';
  }

  function onDropProp(targetId: string) {
    if (!dragPropId || dragPropId === targetId) {
      dragPropId = null;
      dropTargetId = null;
      return;
    }
    const ti = rowProps.findIndex((p) => p.id === targetId);
    const di = rowProps.findIndex((p) => p.id === dragPropId);
    if (ti >= 0 && di >= 0) {
      if (di < ti) {
        const next = ti + 1 < rowProps.length ? rowProps[ti + 1].id : null;
        databases.reorderProperty(dbId, dragPropId, targetId, next);
      } else {
        const prev = ti > 0 ? rowProps[ti - 1].id : databases.props(dbId).find((p) => p.type === 'title')?.id ?? null;
        databases.reorderProperty(dbId, dragPropId, prev, targetId);
      }
    }
    dragPropId = null;
    dropTargetId = null;
  }

  async function addProp(e: MouseEvent) {
    const el = e.currentTarget as Element;
    const p = await databases.addProperty(dbId, 'text');
    if (p) menuFor = { prop: p, el, fresh: true };
  }

  function relationLinkedIds(rp: Property): string[] {
    if (!row) return [];
    const v = databases.get(row, rp);
    return Array.isArray(v) ? (v as string[]) : [];
  }

  function unlinkRel(rp: Property, targetId: string) {
    if (!row) return;
    const next = relationLinkedIds(rp).filter((id) => id !== targetId);
    databases.setOne(row, rp, next);
  }

  async function addNewRelated(rp: Property) {
    if (!row) return;
    const targetDb = rp.config.database;
    if (!targetDb) {
      ui.toast('Select a target database first');
      return;
    }
    const created = await databases.addRow(targetDb, { title: 'Untitled' });
    if (created) {
      const cur = relationLinkedIds(rp);
      databases.setOne(row, rp, rp.config.parent ? [created.id] : [...cur, created.id]);
      store.open(created.id);
      ui.focusTitle = created.id;
    }
  }

  function cardPreviewFields(rp: Property, targetRow: DbRow): { label: string; value: string }[] {
    const targetDb = rp.config.database;
    if (!targetDb) return [];
    const tProps = databases.props(targetDb).filter((p) => p.type !== 'title' && p.type !== 'relation');
    const chosenIds = layout.relationCardProps?.[rp.id];
    const pool =
      chosenIds && chosenIds.length
        ? chosenIds.map((id) => tProps.find((p) => p.id === id)).filter((p): p is Property => !!p)
        : tProps.filter(
            (p) =>
              ['phone', 'email', 'select', 'status', 'date', 'url'].includes(p.type) ||
              /\b(phone|phones|email|emails|company|role)\b/i.test(p.name),
          );
    const out: { label: string; value: string }[] = [];
    for (const tp of pool) {
      const txt = databases.text(targetRow, tp);
      if (txt) out.push({ label: tp.name, value: txt });
      if (out.length >= 3) break;
    }
    return out;
  }

  const customTabs = $derived(
    (layout.tabs ?? []).filter((tb) => tb.kind !== 'content' && tb.relationProp),
  );
  const activeRelTabProp = $derived.by(() => {
    if (activeTab === 'content') return null;
    const tb = customTabs.find((x) => x.id === activeTab);
    return tb?.relationProp ? rowProps.find((p) => p.id === tb.relationProp) ?? null : null;
  });
</script>

{#if row}
  <div class="row-shell">
    <!-- HEADING PINNED BAR -->
    {#if pinnedProps.length > 0}
      <div class="pinned-bar">
        {#each pinnedProps as pp (pp.id)}
          <div class="pin-item">
            <button
              type="button"
              class="pin-name"
              onclick={(e) => (menuFor = { prop: pp, el: e.currentTarget as Element })}
              oncontextmenu={(e) => { e.preventDefault(); menuFor = { prop: pp, el: e.currentTarget as Element }; }}
            >
              {#if showIcons}<Icon name={typeInfo(pp.type).icon} size={13} />{/if}
              {#if showLabels}<span>{pp.name}</span>{/if}
            </button>
            <button
              type="button"
              class="pin-val"
              disabled={!editable(pp)}
              onclick={(e) => editable(pp) && (editing = { prop: pp, el: e.currentTarget as Element })}
            >
              {#if isEmpty(pp)}
                <span class="empty-val">Empty</span>
              {:else}
                <Value {dbId} {row} prop={pp} />
              {/if}
            </button>
          </div>
        {/each}
      </div>
    {/if}

    <!-- TABBED BAR (if structure === 'tabbed' or has custom tabs or side panel) -->
    {#if structure === 'tabbed' || customTabs.length > 0 || showSideToggle}
      <div class="notion-tabs-row">
        <div class="tabs-left">
          <button
            type="button"
            class="n-tab"
            class:active={activeTab === 'content'}
            onclick={() => (activeTab = 'content')}
          >
            <Icon name="page" size={13} />
            <span>Content</span>
          </button>
          {#each customTabs as tb (tb.id)}
            {@const rp = tb.relationProp ? rowProps.find((p) => p.id === tb.relationProp) : undefined}
            {@const count = rp ? relationLinkedIds(rp).length : 0}
            <button
              type="button"
              class="n-tab"
              class:active={activeTab === tb.id}
              onclick={() => (activeTab = tb.id)}
            >
              <Icon name="relation" size={13} />
              <span>{tb.name}</span>
              {#if count > 0}<span class="tab-badge">{count}</span>{/if}
            </button>
          {/each}
        </div>
        <div class="tabs-right">
          <button
            type="button"
            class="tab-tool"
            onclick={() => (showProps = !showProps)}
            title={showProps ? 'Collapse details' : 'View details'}
          >
            <Icon name={showProps ? 'chevron-down' : 'chevron-right'} size={13} />
            <span>{showProps ? 'Hide details' : 'View details'}</span>
          </button>
          <button
            type="button"
            class="tab-tool"
            onclick={() => (ui.customizeLayout = dbId)}
            title="Customize page layout"
          >
            <Icon name="sliders" size={13} />
            <span>Layout</span>
          </button>
          {#if showSideToggle}
            <button
              type="button"
              class="tab-tool"
              class:active={sideOpen}
              onclick={() => onToggleSide?.()}
              title={sideOpen ? 'Hide side panel' : 'Open side panel'}
            >
              <Icon name="split" size={13} />
            </button>
          {/if}
        </div>
      </div>
    {/if}

    <!-- RELATION TAB CONTENT WHEN A RELATION TAB IS ACTIVE -->
    {#if activeRelTabProp}
      {@const ids = relationLinkedIds(activeRelTabProp)}
      <div class="rel-tab-view">
        <div class="rel-head-row">
          <span class="rel-sec-title">{activeRelTabProp.name} ({ids.length})</span>
          <div class="rel-head-actions">
            <button
              type="button"
              class="rel-action"
              onclick={(e) => (linkingRel = { prop: activeRelTabProp, el: e.currentTarget as Element })}
            >
              <Icon name="relation" size={12} /> Link existing
            </button>
            <button type="button" class="rel-action" onclick={() => void addNewRelated(activeRelTabProp)}>
              <Icon name="plus" size={12} /> Add new
            </button>
          </div>
        </div>
        {#if ids.length === 0}
          <div class="rel-empty-tab">No {activeRelTabProp.name} linked yet.</div>
        {:else}
          <div class="rel-cards-grid">
            {#each ids as tid (tid)}
              {@const tp = store.byId.get(tid)}
              {@const tr = databases.rows[tid]}
              {@const preview = tr ? cardPreviewFields(activeRelTabProp, tr) : []}
              <div class="rel-card">
                <button type="button" class="rel-card-main" onclick={() => store.open(tid)}>
                  <span class="rc-top">
                    <span class="rc-ico">{#if tp?.icon}<PageIcon icon={tp.icon} />{:else}<Icon name="page" size={13} />{/if}</span>
                    <span class="rc-title">{tp?.title || t('common.untitled')}</span>
                  </span>
                  {#if preview.length > 0}
                    <div class="rc-props">
                      {#each preview as f (f.label)}
                        <span class="rc-kv"><span class="rc-k">{f.label}:</span> {f.value}</span>
                      {/each}
                    </div>
                  {/if}
                </button>
                <button type="button" class="rc-unlink" onclick={() => unlinkRel(activeRelTabProp, tid)} title="Unlink">
                  <Icon name="minus" size={11} />
                </button>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    {:else if showProps}
      <!-- MAIN PROPERTY GROUP -->
      <section class="props" aria-label="Properties">
        <div class="sec-micro-head">Properties</div>
        {#each visibleMain as p (p.id)}
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            class="prop"
            class:drop-target={dropTargetId === p.id && dragPropId !== p.id}
            ondragover={(e) => {
              if (!dragPropId) return;
              e.preventDefault();
              dropTargetId = p.id;
            }}
            ondragleave={() => {
              if (dropTargetId === p.id) dropTargetId = null;
            }}
            ondrop={(e) => {
              e.preventDefault();
              onDropProp(p.id);
            }}
          >
            <button
              type="button"
              class="prop-drag"
              draggable="true"
              ondragstart={() => (dragPropId = p.id)}
              ondragend={() => {
                dragPropId = null;
                dropTargetId = null;
              }}
              data-tip="Drag to reorder"
              aria-label="Drag to reorder {p.name}"
            >
              <Icon name="grip" size={12} />
            </button>
            <button
              type="button"
              class="name"
              data-row-prop={p.id}
              onclick={(e) => (menuFor = { prop: p, el: e.currentTarget as Element })}
              oncontextmenu={(e) => {
                e.preventDefault();
                menuFor = { prop: p, el: e.currentTarget as Element };
              }}
              data-tip={p.config.description || undefined}
            >
              {#if showIcons}<Icon name={typeInfo(p.type).icon} size={14} />{/if}
              <span class="name-t">{p.name}</span>
            </button>
            <button
              type="button"
              class="value"
              class:empty={isEmpty(p)}
              class:readonly={!editable(p)}
              onclick={(e) => editable(p) && (editing = { prop: p, el: e.currentTarget as Element })}
            >
              {#if isEmpty(p)}
                <span class="empty-t">Empty</span>
              {:else}
                <Value {dbId} {row} prop={p} />
              {/if}
            </button>
          </div>
        {/each}

        <div class="prop-footer-actions">
          {#if foldedEmptyCount > 0}
            <button type="button" class="foot-btn" onclick={() => (showAll = !showAll)}>
              <Icon name={showAll ? 'chevron-up' : 'chevron-down'} size={13} />
              <span>{showAll ? 'Hide empty properties' : `${foldedEmptyCount} more properties`}</span>
            </button>
          {/if}
          {#if alwaysHiddenCount > 0}
            <button type="button" class="foot-btn subtle" onclick={() => (showHidden = !showHidden)}>
              <Icon name={showHidden ? 'eye-off' : 'eye'} size={12} />
              <span>{showHidden ? 'Hide hidden' : `${alwaysHiddenCount} hidden`}</span>
            </button>
          {/if}
          <button type="button" class="foot-btn subtle" onclick={addProp}>
            <Icon name="plus" size={12} />
            <span>Add a property</span>
          </button>
        </div>
      </section>

      <!-- RELATIONS GROUP (CLEAN NOTION STACKED ROWS + LINK UNDERNEATH) -->
      {#if relGroupProps.length > 0}
        <section class="rel-group-sec" aria-label="Relations">
          {#each relGroupProps as rp (rp.id)}
            {@const ids = relationLinkedIds(rp)}
            <div class="rel-group-row">
              <button
                type="button"
                class="rel-sec-label"
                onclick={(e) => (menuFor = { prop: rp, el: e.currentTarget as Element })}
                oncontextmenu={(e) => {
                  e.preventDefault();
                  menuFor = { prop: rp, el: e.currentTarget as Element };
                }}
              >
                <Icon name="relation" size={12} />
                <span>{rp.name}</span>
                {#if ids.length > 0}<span class="rel-count">{ids.length}</span>{/if}
              </button>
              {#if ids.length > 0}
                <div class="rel-list">
                  {#each ids as tid (tid)}
                    {@const tp = store.byId.get(tid)}
                    {@const tr = databases.rows[tid]}
                    {@const preview = tr ? cardPreviewFields(rp, tr) : []}
                    <div class="rel-row-item">
                      <button type="button" class="rel-row-main" onclick={() => store.open(tid)}>
                        <span class="rc-ico">{#if tp?.icon}<PageIcon icon={tp.icon} />{:else}<Icon name="page" size={14} />{/if}</span>
                        <span class="rc-title">{tp?.title || t('common.untitled')}</span>
                        {#if preview.length > 0}
                          <span class="rc-inline-props">
                            {#each preview as f (f.label)}
                              <span class="rc-inline-v">{f.value}</span>
                            {/each}
                          </span>
                        {/if}
                      </button>
                      <button type="button" class="rc-unlink" onclick={() => unlinkRel(rp, tid)} title="Unlink">
                        <Icon name="minus" size={11} />
                      </button>
                    </div>
                  {/each}
                </div>
              {/if}
              <div class="rel-actions-under">
                <button
                  type="button"
                  class="rel-action"
                  onclick={(e) => (linkingRel = { prop: rp, el: e.currentTarget as Element })}
                >
                  <Icon name="relation" size={12} /> Link existing
                </button>
                <button type="button" class="rel-action" onclick={() => void addNewRelated(rp)}>
                  <Icon name="plus" size={12} /> Add new
                </button>
              </div>
            </div>
          {/each}
        </section>
      {/if}

      <!-- COMPACT RELATIONS -->
      {#if relCompactProps.length > 0}
        <section class="rel-compact-sec">
          <div class="sec-micro-head">Relations</div>
          {#each relCompactProps as rp (rp.id)}
            {@const ids = relationLinkedIds(rp)}
            <div class="compact-rel-row">
              <button
                type="button"
                class="compact-add"
                onclick={(e) => (linkingRel = { prop: rp, el: e.currentTarget as Element })}
              >
                <Icon name="relation" size={12} />
                <span>Add {rp.name}</span>
              </button>
              {#each ids as tid (tid)}
                {@const tp = store.byId.get(tid)}
                <button type="button" class="compact-pill" onclick={() => store.open(tid)}>
                  {#if tp?.icon}<PageIcon icon={tp.icon} />{:else}<Icon name="page" size={12} />{/if}
                  <span>{tp?.title || t('common.untitled')}</span>
                </button>
              {/each}
            </div>
          {/each}
        </section>
      {/if}
    {/if}
  </div>
{/if}

{#if editing && row}
  <CellEditor {dbId} {row} prop={editing.prop} anchor={editing.el} onclose={() => (editing = null)} />
{/if}
{#if menuFor}
  <PropertyMenu {dbId} prop={menuFor.prop} anchor={menuFor.el} fresh={menuFor.fresh} onclose={() => (menuFor = null)} />
{/if}
{#if linkingRel && row}
  <Popover anchor={linkingRel.el} width={480} onclose={() => (linkingRel = null)} label={linkingRel.prop.name}>
    <RelationPicker
      {row}
      prop={linkingRel.prop}
      onchange={(ids) => linkingRel && row && databases.setOne(row, linkingRel.prop, ids)}
      onclose={() => (linkingRel = null)}
    />
  </Popover>
{/if}

<style>
  .row-shell {
    margin: 2px 0 18px;
    padding-bottom: 12px;
    border-bottom: 0.5px solid var(--hairline);
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .pinned-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: 10px 28px;
    margin-bottom: 2px;
  }
  .pin-item {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 3px;
    min-width: 72px;
    padding: 2px 4px;
    border-radius: var(--r-xs);
  }
  .pin-name {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--text-3);
    font-size: 12px;
    line-height: 1.3;
  }
  .pin-name:hover {
    color: var(--text);
  }
  .pin-val {
    display: inline-flex;
    align-items: center;
    min-height: 24px;
    padding: 1px 3px;
    margin-left: -3px;
    border-radius: var(--r-xs);
    font-size: var(--fs-ui);
  }
  .pin-val:not(:disabled):hover {
    background: var(--fill);
  }
  .empty-val {
    color: var(--text-3);
    font-size: 12.5px;
  }
  .notion-tabs-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    border-bottom: 1px solid var(--hairline);
    padding-bottom: 0;
  }
  .tabs-left,
  .tabs-right {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }
  .n-tab {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 30px;
    padding: 0 2px;
    font-size: 13px;
    color: var(--text-3);
    border-bottom: 2px solid transparent;
    margin-bottom: -1px;
  }
  .n-tab:hover {
    color: var(--text);
  }
  .n-tab.active {
    color: var(--text);
    font-weight: var(--fw-500);
    border-bottom-color: var(--text);
  }
  .tab-badge {
    padding: 0 5px;
    border-radius: 99px;
    background: var(--fill-2);
    font-size: 11px;
    color: var(--text-2);
  }
  .tab-tool {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 24px;
    padding: 0 6px;
    border-radius: var(--r-xs);
    font-size: 12px;
    color: var(--text-3);
    opacity: 0.72;
  }
  .tab-tool:hover,
  .tab-tool.active {
    opacity: 1;
    background: var(--fill);
    color: var(--text);
  }
  .props {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .prop {
    position: relative;
    display: flex;
    align-items: flex-start;
    min-height: 30px;
    border-radius: var(--r-xs);
  }
  .prop.drop-target {
    box-shadow: 0 -2px 0 0 var(--accent);
  }
  .prop-drag {
    flex: none;
    display: grid;
    place-items: center;
    width: 18px;
    height: 30px;
    margin-left: -18px;
    color: var(--text-3);
    opacity: 0;
    cursor: grab;
    transition: opacity var(--dur-fast) var(--ease);
  }
  .prop:hover .prop-drag {
    opacity: 0.7;
  }
  .prop-drag:hover {
    opacity: 1 !important;
    color: var(--text);
  }
  .name {
    flex: none;
    display: flex;
    align-items: center;
    gap: 7px;
    width: 158px;
    height: 30px;
    padding: 0 8px 0 6px;
    border-radius: var(--r-xs);
    color: var(--text-3);
    font-size: var(--fs-ui);
    text-align: left;
  }
  .name:hover {
    background: var(--fill);
    color: var(--text);
  }
  .name-t {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .value {
    flex: 1;
    min-width: 0;
    min-height: 30px;
    padding: 4px 8px;
    border-radius: var(--r-xs);
    text-align: left;
    font-size: var(--fs-ui);
  }
  .value:not(.readonly):hover {
    background: var(--fill);
  }
  .value.readonly {
    cursor: default;
  }
  .empty-t {
    color: var(--text-3);
    opacity: 0;
  }
  .value:hover .empty-t,
  .prop:hover .empty-t {
    opacity: 1;
  }
  .prop-footer-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin-top: 4px;
  }
  .sec-micro-head {
    padding: 2px 6px 4px;
    font-size: 12px;
    font-weight: var(--fw-500);
    color: var(--text-3);
  }
  .foot-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 26px;
    padding: 0 8px;
    border-radius: var(--r-xs);
    font-size: var(--fs-footnote);
    color: var(--text-3);
  }
  .foot-btn.subtle {
    opacity: 0.6;
  }
  .props:hover .foot-btn.subtle,
  .foot-btn.subtle:hover {
    opacity: 1;
  }
  .foot-btn:hover {
    background: var(--fill);
    color: var(--text);
  }
  .rel-group-sec {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding-top: 8px;
  }
  .rel-group-row,
  .rel-tab-view {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .rel-sec-label,
  .rel-sec-title {
    display: inline-flex;
    align-items: center;
    align-self: flex-start;
    gap: 6px;
    padding: 2px 6px;
    border-radius: var(--r-xs);
    font-size: 12px;
    font-weight: var(--fw-500);
    color: var(--text-3);
  }
  .rel-sec-label:hover {
    background: var(--fill);
    color: var(--text);
  }
  .rel-count {
    font-size: 11px;
    color: var(--text-3);
  }
  .rel-actions-under {
    display: flex;
    align-items: center;
    gap: 8px;
    padding-left: 2px;
    margin-top: 2px;
  }
  .rel-head-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .rel-head-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .rel-action {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 24px;
    padding: 0 6px;
    border-radius: var(--r-xs);
    font-size: 12.5px;
    color: var(--text-3);
  }
  .rel-action:hover {
    background: var(--fill);
    color: var(--text);
  }
  .rel-list {
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .rel-row-item {
    position: relative;
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 28px;
    padding: 2px 28px 2px 6px;
    border-radius: var(--r-xs);
    transition: background var(--dur-fast) var(--ease);
  }
  .rel-row-item:hover {
    background: var(--fill);
  }
  .rel-row-main {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    text-align: left;
    flex-wrap: wrap;
  }
  .rc-inline-props {
    display: inline-flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px 12px;
    font-size: 12px;
    color: var(--text-3);
  }
  .rc-inline-v {
    white-space: nowrap;
  }
  .rel-row-item:hover .rc-unlink {
    opacity: 1;
    top: 50%;
    transform: translateY(-50%);
    right: 4px;
  }
  .rel-cards-grid {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .rel-card {
    position: relative;
    display: flex;
    align-items: stretch;
    min-width: 170px;
    max-width: 280px;
    border-radius: var(--r-md);
    border: 1px solid var(--hairline);
    background: var(--bg-2);
    transition: background var(--dur-fast) var(--ease), border-color var(--dur-fast) var(--ease);
  }
  .rel-card:hover {
    background: var(--fill);
    border-color: var(--text-3);
  }
  .rel-card-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 8px 26px 8px 10px;
    text-align: left;
  }
  .rc-top {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .rc-ico {
    flex: none;
    display: inline-flex;
    align-items: center;
    color: var(--text-2);
  }
  .rc-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
    font-weight: var(--fw-500);
    color: var(--text);
  }
  .rc-props {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .rc-kv {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 11.5px;
    color: var(--text-2);
  }
  .rc-k {
    color: var(--text-3);
  }
  .rc-unlink {
    position: absolute;
    top: 6px;
    right: 6px;
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border-radius: 50%;
    color: var(--text-3);
    opacity: 0;
  }
  .rel-card:hover .rc-unlink {
    opacity: 1;
  }
  .rc-unlink:hover {
    background: var(--fill-2);
    color: var(--text);
  }
  .rel-empty-tab {
    padding: 12px 6px;
    font-size: 13px;
    color: var(--text-3);
  }
  .rel-compact-sec {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding-top: 6px;
  }
  .compact-rel-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .compact-add {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 24px;
    padding: 0 7px;
    border-radius: var(--r-xs);
    font-size: 12px;
    color: var(--text-3);
  }
  .compact-add:hover {
    background: var(--fill);
    color: var(--text);
  }
  .compact-pill {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 24px;
    padding: 0 8px;
    border-radius: var(--r-xs);
    background: var(--fill);
    font-size: 12px;
    color: var(--text);
  }
  .compact-pill:hover {
    background: var(--fill-2);
  }
</style>
