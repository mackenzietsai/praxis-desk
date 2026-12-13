<script lang="ts">
  /**
   * Notion Customize Layout Builder:
   * - Top bar: Preview toggle | Cancel | Apply to all pages | Reset to default
   * - Interactive layout canvas mirroring live DB row (Heading / Tabs / Property group / Relations group / Side Panel)
   * - Right Inspector: Page settings (Simple vs Tabbed, Options) + Module settings (Pinned, Visibility, Sections, Card Previews, Tabs, Panel)
   */
  import { untrack } from 'svelte';
  import Icon from '../components/Icon.svelte';
  import PageIcon from '../components/PageIcon.svelte';
  import Switch from '../ui/Switch.svelte';
  import Value from './Value.svelte';
  import { databases } from '../databases.svelte';
  import { store } from '../store.svelte';
  import { ui } from '../ui.svelte';
  import { typeInfo } from './schema';
  import type { PageLayoutConfig, PropVisibility, Property } from '../types';

  let { dbId, onclose }: { dbId: string; onclose: () => void } = $props();

  const dbPage = $derived(store.byId.get(dbId));
  const schema = $derived(databases.schemas[dbId]);
  const allProps = $derived(databases.props(dbId).filter((p) => p.type !== 'title'));
  const relations = $derived(allProps.filter((p) => p.type === 'relation'));
  const rows = $derived(databases.rowsOf(dbId));
  const sampleRow = $derived.by(() => {
    const cur = store.currentId ? databases.rows[store.currentId] : undefined;
    if (cur && cur.dbId === dbId) return cur;
    return rows[0] ?? null;
  });

  function initialDraft(): PageLayoutConfig {
    const saved = untrack(() => databases.schemas[dbId]?.pageLayout);
    const snap = saved ? ($state.snapshot(saved) as PageLayoutConfig) : null;
    return structuredClone(
      snap && Object.keys(snap).length
        ? snap
        : {
            structure: 'simple',
            showIcons: true,
            showLabels: true,
            fullWidth: false,
            databaseTemplates: true,
            inlineComments: true,
            pageDiscussions: true,
            pinned: [],
            visibility: {},
            relationGroup: [],
            relationCardProps: {},
            relationCompact: [],
            panel: [],
            panelOpen: true,
            tabs: [],
            sections: [],
          },
    );
  }

  let draft = $state<PageLayoutConfig>(initialDraft());
  let preview = $state(false);
  let showResetMenu = $state(false);
  let activeModule = $state<'page' | 'heading' | 'props' | 'relations' | 'panel' | 'tabs'>('page');
  let selectedPropId = $state<string | null>(null);
  let selectedRelCard = $state<string | null>(null);
  let dragPropId = $state<string | null>(null);
  let newSectionName = $state('');

  $effect(() => {
    if (!databases.ready(dbId)) void databases.ensure([dbId]);
    for (const r of relations) {
      if (r.config.database && !databases.ready(r.config.database)) {
        void databases.ensure([r.config.database]);
      }
    }
  });

  const pinnedSet = $derived(new Set(draft.pinned ?? []));
  const relGroupSet = $derived(new Set(draft.relationGroup ?? []));
  const relCompactSet = $derived(new Set(draft.relationCompact ?? []));
  const panelSet = $derived(new Set(draft.panel ?? []));

  const pinnedProps = $derived(
    (draft.pinned ?? []).map((id) => allProps.find((p) => p.id === id)).filter((p): p is Property => !!p),
  );
  const relGroupProps = $derived(
    (draft.relationGroup ?? []).map((id) => allProps.find((p) => p.id === id)).filter((p): p is Property => !!p),
  );
  const relCompactProps = $derived(
    (draft.relationCompact ?? []).map((id) => allProps.find((p) => p.id === id)).filter((p): p is Property => !!p),
  );
  const panelProps = $derived(
    (draft.panel ?? []).map((id) => allProps.find((p) => p.id === id)).filter((p): p is Property => !!p),
  );
  const mainProps = $derived(
    allProps.filter(
      (p) => !pinnedSet.has(p.id) && !relGroupSet.has(p.id) && !relCompactSet.has(p.id) && !panelSet.has(p.id),
    ),
  );

  function getVis(id: string): PropVisibility {
    return draft.visibility?.[id] ?? 'not_empty';
  }

  function cycleVis(id: string) {
    const order: PropVisibility[] = ['always', 'not_empty', 'hidden'];
    const next = order[(order.indexOf(getVis(id)) + 1) % order.length];
    draft.visibility = { ...(draft.visibility ?? {}), [id]: next };
  }

  function setVis(id: string, mode: PropVisibility) {
    draft.visibility = { ...(draft.visibility ?? {}), [id]: mode };
  }

  function togglePinned(id: string) {
    const cur = draft.pinned ?? [];
    if (cur.includes(id)) {
      draft.pinned = cur.filter((x) => x !== id);
    } else if (cur.length < 4) {
      draft.pinned = [...cur, id];
      draft.panel = (draft.panel ?? []).filter((x) => x !== id);
      draft.relationGroup = (draft.relationGroup ?? []).filter((x) => x !== id);
    } else {
      ui.toast('Heading holds up to 4 pinned properties');
    }
  }

  function toggleRelationGroup(id: string) {
    const cur = draft.relationGroup ?? [];
    if (cur.includes(id)) {
      draft.relationGroup = cur.filter((x) => x !== id);
    } else {
      draft.relationGroup = [...cur, id];
      draft.relationCompact = (draft.relationCompact ?? []).filter((x) => x !== id);
      draft.panel = (draft.panel ?? []).filter((x) => x !== id);
      draft.pinned = (draft.pinned ?? []).filter((x) => x !== id);
    }
  }

  function toggleRelationCompact(id: string) {
    const cur = draft.relationCompact ?? [];
    if (cur.includes(id)) {
      draft.relationCompact = cur.filter((x) => x !== id);
    } else {
      draft.relationCompact = [...cur, id];
      draft.relationGroup = (draft.relationGroup ?? []).filter((x) => x !== id);
    }
  }

  function togglePanel(id: string) {
    const cur = draft.panel ?? [];
    if (cur.includes(id)) {
      draft.panel = cur.filter((x) => x !== id);
    } else {
      draft.panel = [...cur, id];
      draft.pinned = (draft.pinned ?? []).filter((x) => x !== id);
      draft.relationGroup = (draft.relationGroup ?? []).filter((x) => x !== id);
    }
  }

  function toggleCardPreviewProp(relPropId: string, targetPropId: string) {
    const map = draft.relationCardProps ?? {};
    const cur = map[relPropId] ?? [];
    const next = cur.includes(targetPropId) ? cur.filter((x) => x !== targetPropId) : [...cur, targetPropId];
    draft.relationCardProps = { ...map, [relPropId]: next };
  }

  function addSection() {
    const name = newSectionName.trim() || `Section ${(draft.sections?.length ?? 0) + 1}`;
    const id = 'sec_' + Math.random().toString(36).slice(2, 7);
    draft.sections = [...(draft.sections ?? []), { id, name, properties: [] }];
    newSectionName = '';
  }

  function addRelationTab(relProp: Property) {
    const tabs = draft.tabs ?? [{ id: 'content', name: 'Content', kind: 'content' as const }];
    if (tabs.some((t) => t.relationProp === relProp.id)) return;
    draft.tabs = [...tabs, { id: 'tab_' + relProp.id, name: relProp.name, kind: 'relation', relationProp: relProp.id }];
  }

  function removeTab(tabId: string) {
    draft.tabs = (draft.tabs ?? []).filter((t) => t.id !== tabId || t.kind === 'content');
  }

  function dropOnProp(targetId: string) {
    if (!dragPropId || dragPropId === targetId) return;
    const list = allProps;
    const ti = list.findIndex((p) => p.id === targetId);
    const di = list.findIndex((p) => p.id === dragPropId);
    if (ti < 0 || di < 0) return;
    if (di < ti) {
      const next = ti + 1 < list.length ? list[ti + 1].id : null;
      databases.reorderProperty(dbId, dragPropId, targetId, next);
    } else {
      const prev = ti > 0 ? list[ti - 1].id : databases.props(dbId).find((p) => p.type === 'title')?.id ?? null;
      databases.reorderProperty(dbId, dragPropId, prev, targetId);
    }
    dragPropId = null;
  }

  function switchStructure(mode: 'simple' | 'tabbed') {
    draft.structure = mode;
    if (mode === 'tabbed') {
      // Seed sensible Notion-style Tabbed defaults on first switch when empty
      if (!(draft.tabs && draft.tabs.length)) {
        draft.tabs = [{ id: 'content', name: 'Content', kind: 'content' }];
      }
      if (!(draft.pinned?.length) && !(draft.relationGroup?.length)) {
        const autoPin = allProps
          .filter((p) => ['status', 'select', 'date'].includes(p.type))
          .slice(0, 4)
          .map((p) => p.id);
        if (autoPin.length) draft.pinned = autoPin;
        const autoRels = relations.filter((r) => !/block/i.test(r.name)).slice(0, 4).map((r) => r.id);
        if (autoRels.length) draft.relationGroup = autoRels;
      }
    }
  }

  async function applyToAll() {
    await databases.savePageLayout(dbId, draft);
    ui.toast('Page layout applied to all pages in ' + (dbPage?.title || 'database'));
    onclose();
  }

  async function resetToDefault() {
    await databases.savePageLayout(dbId, null);
    ui.toast('Reset to default page layout');
    onclose();
  }

  const inspectedProp = $derived(selectedPropId ? allProps.find((p) => p.id === selectedPropId) ?? null : null);
  const inspectedRelCardProp = $derived(selectedRelCard ? relations.find((p) => p.id === selectedRelCard) ?? null : null);
  const inspectedRelTargets = $derived(
    inspectedRelCardProp?.config.database
      ? databases.props(inspectedRelCardProp.config.database).filter((p) => p.type !== 'title')
      : [],
  );
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="builder-backdrop" onkeydown={(e) => e.key === 'Escape' && onclose()}>
  <div class="builder-shell">
    <header class="builder-top">
      <div class="top-left">
        <span class="db-badge">
          {#if dbPage?.icon}<PageIcon icon={dbPage.icon} />{:else}<Icon name="database" size={14} />{/if}
          <span>{dbPage?.title || 'Database'}</span>
        </span>
        <span class="top-sep">/</span>
        <span class="top-title">Customize layout</span>
      </div>

      <div class="top-actions">
        <button type="button" class="btn-ghost" class:on={preview} onclick={() => (preview = !preview)}>
          <Icon name={preview ? 'eye-off' : 'eye'} size={14} />
          <span>{preview ? 'Exit preview' : 'Preview'}</span>
        </button>
        <button type="button" class="btn-ghost" onclick={onclose}>Cancel</button>
        <div class="apply-split">
          <button type="button" class="btn-primary" onclick={() => void applyToAll()}>
            Apply to all pages
          </button>
          <button
            type="button"
            class="btn-primary split-caret"
            onclick={() => (showResetMenu = !showResetMenu)}
            aria-label="Layout options"
          >
            <Icon name="chevron-down" size={13} />
          </button>
          {#if showResetMenu}
            <div class="reset-drop">
              <button type="button" class="drop-item danger" onclick={() => void resetToDefault()}>
                <Icon name="restore" size={13} />
                <span>Reset to original page layout</span>
              </button>
            </div>
          {/if}
        </div>
      </div>
    </header>

    <div class="builder-body">
      <div class="canvas-pane">
        <div class="canvas-page" class:wide={draft.fullWidth}>
          <div class="canvas-main">
            <!-- HEADING MODULE -->
            <!-- svelte-ignore a11y_click_events_have_key_events -->
            <div
              class="module"
              class:editable={!preview}
              class:selected={!preview && activeModule === 'heading'}
              onclick={() => !preview && (activeModule = 'heading')}
            >
              {#if !preview}<span class="mod-tag">Heading</span>{/if}
              {#if draft.structure === 'tabbed' || pinnedProps.length > 0}
                <div class="pinned-strip">
                  {#each pinnedProps as p (p.id)}
                    <div class="pin-pill">
                      {#if draft.showLabels !== false}
                        <span class="pin-lbl">{p.name}</span>
                      {/if}
                      <span class="pin-val">
                        {#if sampleRow}
                          <Value {dbId} row={sampleRow} prop={p} />
                        {:else}
                          <span class="muted">Empty</span>
                        {/if}
                      </span>
                    </div>
                  {/each}
                  {#if !preview && pinnedProps.length < 4}
                    <button
                      type="button"
                      class="pin-add"
                      onclick={(e) => {
                        e.stopPropagation();
                        activeModule = 'heading';
                      }}
                    >
                      + Pin property ({pinnedProps.length}/4)
                    </button>
                  {/if}
                </div>
              {/if}

              <h1 class="sample-title">
                {#if sampleRow}
                  {store.byId.get(sampleRow.id)?.title || 'Sample page'}
                {:else}
                  New page
                {/if}
              </h1>
              <div class="meta-bar">
                <span class="meta-chip">View details</span>
                <span class="meta-chip">Backlinks</span>
              </div>
            </div>

            <!-- TABS BAR (when Tabbed) -->
            {#if draft.structure === 'tabbed'}
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <div
                class="tabs-bar module"
                class:editable={!preview}
                class:selected={!preview && activeModule === 'tabs'}
                onclick={() => !preview && (activeModule = 'tabs')}
              >
                <span class="tab-item active">Content</span>
                {#each (draft.tabs ?? []).filter((t) => t.kind !== 'content') as tb (tb.id)}
                  <span class="tab-item">{tb.name}</span>
                {/each}
                {#if !preview}
                  <span class="tab-add">+ Add tab</span>
                {/if}
              </div>
            {/if}

            <!-- PROPERTY GROUP MODULE -->
            <!-- svelte-ignore a11y_click_events_have_key_events -->
            <div
              class="module"
              class:editable={!preview}
              class:selected={!preview && activeModule === 'props'}
              onclick={() => !preview && ((activeModule = 'props'), (selectedPropId = null))}
            >
              {#if !preview}<span class="mod-tag">Property group</span>{/if}
              <div class="prop-list">
                {#each mainProps as p (p.id)}
                  {@const vis = getVis(p.id)}
                  <div
                    class="b-prop"
                    class:focused={!preview && selectedPropId === p.id}
                    draggable={!preview}
                    ondragstart={() => (dragPropId = p.id)}
                    ondragover={(e) => e.preventDefault()}
                    ondrop={() => dropOnProp(p.id)}
                    onclick={(e) => {
                      if (preview) return;
                      e.stopPropagation();
                      activeModule = 'props';
                      selectedPropId = p.id;
                    }}
                  >
                    {#if !preview}
                      <span class="b-grip"><Icon name="grip" size={12} /></span>
                    {/if}
                    <span class="b-name">
                      {#if draft.showIcons !== false}
                        <Icon name={typeInfo(p.type).icon} size={13} />
                      {/if}
                      <span>{p.name}</span>
                    </span>
                    <span class="b-val">
                      {#if sampleRow}
                        <Value {dbId} row={sampleRow} prop={p} />
                      {:else}
                        <span class="muted">Empty</span>
                      {/if}
                    </span>
                    {#if !preview}
                      <button
                        type="button"
                        class="vis-chip"
                        class:dim={vis === 'hidden'}
                        onclick={(e) => {
                          e.stopPropagation();
                          cycleVis(p.id);
                        }}
                        title="Click to cycle visibility"
                      >
                        <Icon name={vis === 'hidden' ? 'eye-off' : 'eye'} size={12} />
                        <span>{vis === 'always' ? 'Always' : vis === 'hidden' ? 'Hidden' : 'If empty hide'}</span>
                      </button>
                    {/if}
                  </div>
                {/each}
              </div>
            </div>

            <!-- RELATIONS GROUP MODULE -->
            {#if draft.structure === 'tabbed' || relGroupProps.length > 0}
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <div
                class="module"
                class:editable={!preview}
                class:selected={!preview && activeModule === 'relations'}
                onclick={() => !preview && (activeModule = 'relations')}
              >
                {#if !preview}<span class="mod-tag">Relations group</span>{/if}
                {#if relGroupProps.length === 0}
                  <div class="empty-mod">Click Relations group on right panel to add relation cards (e.g. Project, Deals, People)</div>
                {:else}
                  <div class="rel-group-preview">
                    {#each relGroupProps as rp (rp.id)}
                      {@const linked = sampleRow && Array.isArray(sampleRow.cells[rp.id]) ? (sampleRow.cells[rp.id] as string[]) : []}
                      <div class="rel-block">
                        <div class="rel-block-head">
                          <span class="rel-title">{rp.name}</span>
                          {#if !preview}
                            <button
                              type="button"
                              class="mini-cfg"
                              onclick={(e) => {
                                e.stopPropagation();
                                activeModule = 'relations';
                                selectedRelCard = rp.id;
                              }}
                            >
                              Card preview props ({(draft.relationCardProps?.[rp.id] ?? []).length})
                            </button>
                          {/if}
                        </div>
                        <div class="rel-cards-row">
                          {#each linked.slice(0, 3) as tid (tid)}
                            {@const tp = store.byId.get(tid)}
                            <div class="rel-card-sample">
                              {#if tp?.icon}<PageIcon icon={tp.icon} />{:else}<Icon name="page" size={12} />{/if}
                              <span>{tp?.title || 'Linked page'}</span>
                            </div>
                          {/each}
                          <span class="rel-btn-ghost">↗ Link existing</span>
                          <span class="rel-btn-ghost">+ Add new</span>
                        </div>
                      </div>
                    {/each}
                  </div>
                {/if}
              </div>
            {/if}

            <!-- BODY PREVIEW -->
            <div class="body-preview">
              <div class="bp-line long"></div>
              <div class="bp-line med"></div>
              <div class="bp-line short"></div>
            </div>
          </div>

          <!-- COLLAPSIBLE SIDE PANEL -->
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
          {#if draft.structure === 'tabbed' && (panelProps.length > 0 || !preview)}
            <aside
              class="canvas-side module"
              class:editable={!preview}
              class:selected={!preview && activeModule === 'panel'}
              onclick={() => !preview && (activeModule = 'panel')}
            >
              {#if !preview}<span class="mod-tag">Side panel</span>{/if}
              <div class="side-head">Details</div>
              {#each panelProps as pp (pp.id)}
                <div class="side-prop">
                  <div class="side-lbl">{pp.name}</div>
                  <div class="side-val">
                    {#if sampleRow}
                      <Value {dbId} row={sampleRow} prop={pp} />
                    {:else}
                      <span class="muted">Empty</span>
                    {/if}
                  </div>
                </div>
              {/each}
              {#if panelProps.length === 0}
                <div class="empty-mod">Add properties to Side panel from right inspector</div>
              {/if}
            </aside>
          {/if}
        </div>
      </div>

      <!-- RIGHT INSPECTOR -->
      <aside class="inspector">
        <div class="insp-tabs">
          <button type="button" class:on={activeModule === 'page'} onclick={() => (activeModule = 'page')}>Page</button>
          <button type="button" class:on={activeModule === 'heading'} onclick={() => (activeModule = 'heading')}>Heading</button>
          <button type="button" class:on={activeModule === 'props'} onclick={() => (activeModule = 'props')}>Props</button>
          <button type="button" class:on={activeModule === 'relations'} onclick={() => (activeModule = 'relations')}>Relations</button>
          <button type="button" class:on={activeModule === 'panel'} onclick={() => (activeModule = 'panel')}>Panel</button>
        </div>

        <div class="insp-scroll">
          {#if activeModule === 'page'}
            <div class="insp-sec">
              <div class="insp-h">Structure</div>
              <div class="struct-grid">
                <button
                  type="button"
                  class="struct-card"
                  class:active={(draft.structure ?? 'simple') === 'simple'}
                  onclick={() => switchStructure('simple')}
                >
                  <div class="sc-wire simple"><span></span><span></span><span></span></div>
                  <span>Simple</span>
                </button>
                <button
                  type="button"
                  class="struct-card"
                  class:active={draft.structure === 'tabbed'}
                  onclick={() => switchStructure('tabbed')}
                >
                  <div class="sc-wire tabbed">
                    <div class="sc-main"><span></span><span></span></div>
                    <div class="sc-side"></div>
                  </div>
                  <span>Tabbed</span>
                </button>
              </div>
            </div>

            <div class="insp-sec">
              <div class="insp-h">Options</div>
              <div class="opt-row">
                <span>Property icons</span>
                <Switch on={draft.showIcons !== false} label="Property icons" onchange={() => (draft.showIcons = draft.showIcons === false)} />
              </div>
              <div class="opt-row">
                <span>Pinned property labels</span>
                <Switch on={draft.showLabels !== false} label="Pinned property labels" onchange={() => (draft.showLabels = draft.showLabels === false)} />
              </div>
              <div class="opt-row">
                <span>Full width default</span>
                <Switch on={!!draft.fullWidth} label="Full width" onchange={() => (draft.fullWidth = !draft.fullWidth)} />
              </div>
              <div class="opt-row">
                <span>Database templates</span>
                <Switch on={draft.databaseTemplates !== false} label="Database templates" onchange={() => (draft.databaseTemplates = draft.databaseTemplates === false)} />
              </div>
              <div class="opt-row">
                <span>Open side panel by default</span>
                <Switch on={draft.panelOpen !== false} label="Side panel open" onchange={() => (draft.panelOpen = draft.panelOpen === false)} />
              </div>
            </div>
          {:else if activeModule === 'heading'}
            <div class="insp-sec">
              <div class="insp-h">Pinned properties (max 4)</div>
              <p class="insp-note">Displayed horizontally right under the page title.</p>
              {#each allProps as p (p.id)}
                <button type="button" class="check-row" class:on={pinnedSet.has(p.id)} onclick={() => togglePinned(p.id)}>
                  <Icon name={typeInfo(p.type).icon} size={13} />
                  <span class="grow">{p.name}</span>
                  {#if pinnedSet.has(p.id)}<Icon name="check" size={13} />{/if}
                </button>
              {/each}
            </div>
          {:else if activeModule === 'props'}
            {#if inspectedProp}
              <div class="insp-sec">
                <button type="button" class="back-link" onclick={() => (selectedPropId = null)}>
                  <Icon name="chevron-left" size={13} /> All properties
                </button>
                <div class="insp-h">{inspectedProp.name}</div>
                <div class="vis-pills">
                  <button type="button" class:on={getVis(inspectedProp.id) === 'always'} onclick={() => setVis(inspectedProp.id, 'always')}>Always show</button>
                  <button type="button" class:on={getVis(inspectedProp.id) === 'not_empty'} onclick={() => setVis(inspectedProp.id, 'not_empty')}>Hide when empty</button>
                  <button type="button" class:on={getVis(inspectedProp.id) === 'hidden'} onclick={() => setVis(inspectedProp.id, 'hidden')}>Always hide</button>
                </div>
                <button type="button" class="act-btn" onclick={() => togglePinned(inspectedProp.id)}>
                  <Icon name="pin" size={13} />
                  <span>{pinnedSet.has(inspectedProp.id) ? 'Unpin from header' : 'Pin to header'}</span>
                </button>
                <button type="button" class="act-btn" onclick={() => togglePanel(inspectedProp.id)}>
                  <Icon name="split" size={13} />
                  <span>{panelSet.has(inspectedProp.id) ? 'Move to main area' : 'Move to side panel'}</span>
                </button>
                <div class="step-row">
                  <button type="button" class="act-btn" onclick={() => databases.movePropertyStep(dbId, inspectedProp.id, -1)}>Move up</button>
                  <button type="button" class="act-btn" onclick={() => databases.movePropertyStep(dbId, inspectedProp.id, 1)}>Move down</button>
                </div>
              </div>
            {:else}
              <div class="insp-sec">
                <div class="insp-h">All properties & visibility</div>
                <p class="insp-note">Drag properties on the canvas to reorder, or click to set visibility.</p>
                {#each allProps as p (p.id)}
                  {@const vis = getVis(p.id)}
                  <div class="prop-ctrl-row">
                    <button type="button" class="prop-pick" onclick={() => (selectedPropId = p.id)}>
                      <Icon name={typeInfo(p.type).icon} size={13} />
                      <span class="grow">{p.name}</span>
                    </button>
                    <button type="button" class="vis-mini" onclick={() => cycleVis(p.id)} title="Cycle visibility">
                      {vis === 'always' ? 'Always' : vis === 'hidden' ? 'Hide' : 'Auto'}
                    </button>
                  </div>
                {/each}
                <div class="add-sec-row">
                  <input class="sec-inp" bind:value={newSectionName} placeholder="Section name..." />
                  <button type="button" class="sec-add" onclick={addSection}>+ Section</button>
                </div>
              </div>
            {/if}
          {:else if activeModule === 'relations'}
            <div class="insp-sec">
              <div class="insp-h">Relations group (cards)</div>
              <p class="insp-note">Checked relations show rich Notion cards with preview properties.</p>
              {#each relations as rp (rp.id)}
                <div class="rel-insp-block">
                  <div class="rel-insp-top">
                    <button type="button" class="check-row" class:on={relGroupSet.has(rp.id)} onclick={() => toggleRelationGroup(rp.id)}>
                      <Icon name="relation" size={13} />
                      <span class="grow">{rp.name}</span>
                      {#if relGroupSet.has(rp.id)}<Icon name="check" size={13} />{/if}
                    </button>
                    <button
                      type="button"
                      class="compact-toggle"
                      class:on={relCompactSet.has(rp.id)}
                      onclick={() => toggleRelationCompact(rp.id)}
                      title="Show as compact relation link bar"
                    >
                      Compact
                    </button>
                    {#if relGroupSet.has(rp.id)}
                      <button
                        type="button"
                        class="compact-toggle"
                        class:on={selectedRelCard === rp.id}
                        onclick={() => (selectedRelCard = selectedRelCard === rp.id ? null : rp.id)}
                      >
                        Fields
                      </button>
                    {/if}
                  </div>
                  {#if selectedRelCard === rp.id && inspectedRelTargets.length > 0}
                    <div class="card-fields-box">
                      <div class="cf-lbl">Show on {rp.name} cards:</div>
                      {#each inspectedRelTargets as tp (tp.id)}
                        {@const chosen = (draft.relationCardProps?.[rp.id] ?? []).includes(tp.id)}
                        <button type="button" class="cf-chip" class:on={chosen} onclick={() => toggleCardPreviewProp(rp.id, tp.id)}>
                          {tp.name}
                        </button>
                      {/each}
                    </div>
                  {/if}
                </div>
              {/each}
            </div>
          {:else if activeModule === 'tabs'}
            <div class="insp-sec">
              <div class="insp-h">Tabs</div>
              <p class="insp-note">Turn any relation into a dedicated tab beside Content.</p>
              {#each (draft.tabs ?? [{ id: 'content', name: 'Content', kind: 'content' }]) as tb (tb.id)}
                <div class="prop-ctrl-row">
                  <span class="grow">{tb.name}</span>
                  {#if tb.kind !== 'content'}
                    <button type="button" class="vis-mini" onclick={() => removeTab(tb.id)}>Remove</button>
                  {/if}
                </div>
              {/each}
              <div class="insp-h" style="margin-top:12px;">Add relation as tab</div>
              {#each relations as rp (rp.id)}
                <button type="button" class="check-row" onclick={() => addRelationTab(rp)}>
                  <Icon name="plus" size={12} />
                  <span class="grow">{rp.name}</span>
                </button>
              {/each}
            </div>
          {:else if activeModule === 'panel'}
            <div class="insp-sec">
              <div class="insp-h">Side panel properties</div>
              <p class="insp-note">Shown in the collapsible right panel in Tabbed layout.</p>
              {#each allProps as p (p.id)}
                <button type="button" class="check-row" class:on={panelSet.has(p.id)} onclick={() => togglePanel(p.id)}>
                  <Icon name={typeInfo(p.type).icon} size={13} />
                  <span class="grow">{p.name}</span>
                  {#if panelSet.has(p.id)}<Icon name="check" size={13} />{/if}
                </button>
              {/each}
            </div>
          {/if}
        </div>
      </aside>
    </div>
  </div>
</div>

<style>
  .builder-backdrop {
    position: fixed;
    inset: 0;
    z-index: 950;
    display: flex;
    background: rgba(0, 0, 0, 0.56);
    backdrop-filter: blur(8px);
  }
  .builder-shell {
    display: flex;
    flex-direction: column;
    width: 100%;
    height: 100%;
    background: var(--bg);
    color: var(--text);
  }
  .builder-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 48px;
    padding: 0 16px;
    border-bottom: 1px solid var(--hairline);
    background: var(--bg);
  }
  .top-left {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: var(--fs-body-ui);
  }
  .db-badge {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-weight: var(--fw-500);
  }
  .top-sep {
    color: var(--text-3);
  }
  .top-title {
    color: var(--text-2);
  }
  .top-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .btn-ghost {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 28px;
    padding: 0 10px;
    border-radius: var(--r-sm);
    font-size: var(--fs-ui);
    color: var(--text-2);
  }
  .btn-ghost:hover,
  .btn-ghost.on {
    background: var(--fill);
    color: var(--text);
  }
  .apply-split {
    position: relative;
    display: inline-flex;
  }
  .btn-primary {
    height: 28px;
    padding: 0 12px;
    border-radius: var(--r-sm) 0 0 var(--r-sm);
    background: #2383e2;
    color: #ffffff;
    font-size: var(--fs-ui);
    font-weight: var(--fw-500);
  }
  .btn-primary:hover {
    background: #1b6ec2;
  }
  .btn-primary.split-caret {
    padding: 0 7px;
    border-radius: 0 var(--r-sm) var(--r-sm) 0;
    border-left: 1px solid rgba(255, 255, 255, 0.25);
  }
  .reset-drop {
    position: absolute;
    top: 34px;
    right: 0;
    z-index: 10;
    min-width: 220px;
    padding: 4px;
    border-radius: var(--r-md);
    background: var(--bg-elevated);
    border: 1px solid var(--hairline);
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.25);
  }
  .drop-item {
    display: flex;
    align-items: center;
    gap: 7px;
    width: 100%;
    padding: 7px 10px;
    border-radius: var(--r-xs);
    font-size: var(--fs-ui);
    color: var(--danger);
    text-align: left;
  }
  .drop-item:hover {
    background: var(--fill);
  }
  .builder-body {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .canvas-pane {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 28px 36px;
    background: var(--bg-2);
  }
  .canvas-page {
    display: flex;
    gap: 20px;
    max-width: 820px;
    margin: 0 auto;
    padding: 28px 32px;
    border-radius: var(--r-lg);
    background: var(--bg);
    border: 1px solid var(--hairline);
    min-height: 540px;
  }
  .canvas-page.wide {
    max-width: 1120px;
  }
  .canvas-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .module {
    position: relative;
    padding: 8px;
    border-radius: var(--r-md);
    border: 1px dashed transparent;
  }
  .module.editable:hover {
    border-color: var(--hairline);
    background: rgba(120, 120, 128, 0.04);
  }
  .module.selected {
    border-color: var(--accent);
    border-style: solid;
    background: rgba(10, 132, 255, 0.04);
  }
  .mod-tag {
    position: absolute;
    top: -9px;
    left: 10px;
    padding: 0 6px;
    border-radius: 4px;
    background: var(--bg);
    font-size: 10px;
    font-weight: var(--fw-600);
    color: var(--text-3);
    text-transform: uppercase;
    letter-spacing: 0.03em;
  }
  .module.selected .mod-tag {
    color: var(--accent);
  }
  .pinned-strip {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 10px;
  }
  .pin-pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 4px 10px;
    border-radius: var(--r-sm);
    background: var(--fill);
    font-size: var(--fs-ui);
  }
  .pin-lbl {
    color: var(--text-3);
    font-size: 12px;
  }
  .pin-add {
    height: 26px;
    padding: 0 8px;
    border-radius: var(--r-sm);
    border: 1px dashed var(--hairline);
    color: var(--text-3);
    font-size: 12px;
  }
  .sample-title {
    margin: 0;
    font-size: 28px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }
  .meta-bar {
    display: flex;
    gap: 8px;
    margin-top: 8px;
  }
  .meta-chip {
    font-size: 12px;
    color: var(--text-3);
    padding: 2px 7px;
    border-radius: var(--r-xs);
    background: var(--fill);
  }
  .tabs-bar {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 8px;
    border-bottom: 1px solid var(--hairline);
  }
  .tab-item {
    padding: 4px 10px;
    border-radius: var(--r-xs);
    font-size: 13px;
    color: var(--text-2);
  }
  .tab-item.active {
    background: var(--fill);
    color: var(--text);
    font-weight: var(--fw-500);
  }
  .tab-add {
    font-size: 12px;
    color: var(--text-3);
  }
  .prop-list {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .b-prop {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 6px;
    border-radius: var(--r-xs);
    font-size: 13px;
  }
  .b-prop:hover,
  .b-prop.focused {
    background: var(--fill);
  }
  .b-grip {
    color: var(--text-3);
    cursor: grab;
  }
  .b-name {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 150px;
    flex: none;
    color: var(--text-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .b-val {
    flex: 1;
    min-width: 0;
  }
  .vis-chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 7px;
    border-radius: var(--r-xs);
    background: var(--bg-2);
    color: var(--text-2);
    font-size: 11px;
  }
  .vis-chip.dim {
    color: var(--text-3);
    opacity: 0.7;
  }
  .rel-group-preview {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .rel-block-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 6px;
  }
  .rel-title {
    font-size: 13px;
    font-weight: var(--fw-500);
    color: var(--text-2);
  }
  .mini-cfg {
    font-size: 11px;
    padding: 2px 7px;
    border-radius: var(--r-xs);
    background: var(--fill);
    color: var(--text-2);
  }
  .rel-cards-row {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .rel-card-sample {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 10px;
    border-radius: var(--r-sm);
    border: 1px solid var(--hairline);
    background: var(--bg-2);
    font-size: 12px;
  }
  .rel-btn-ghost {
    display: inline-flex;
    align-items: center;
    padding: 5px 8px;
    border-radius: var(--r-sm);
    font-size: 12px;
    color: var(--text-3);
  }
  .body-preview {
    padding: 12px 8px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .bp-line {
    height: 10px;
    border-radius: 4px;
    background: var(--fill);
  }
  .bp-line.long { width: 88%; }
  .bp-line.med { width: 64%; }
  .bp-line.short { width: 42%; }
  .canvas-side {
    width: 240px;
    flex: none;
    border-left: 1px solid var(--hairline);
    padding-left: 14px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .side-head {
    font-size: 12px;
    font-weight: var(--fw-600);
    color: var(--text-2);
  }
  .side-prop {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 12px;
  }
  .side-lbl {
    color: var(--text-3);
  }
  .empty-mod {
    font-size: 12px;
    color: var(--text-3);
    padding: 6px 4px;
  }
  .muted {
    color: var(--text-3);
    font-size: 12px;
  }
  .inspector {
    width: 316px;
    flex: none;
    display: flex;
    flex-direction: column;
    border-left: 1px solid var(--hairline);
    background: var(--bg);
  }
  .insp-tabs {
    display: flex;
    border-bottom: 1px solid var(--hairline);
    padding: 6px 8px 0;
    gap: 2px;
  }
  .insp-tabs button {
    padding: 6px 8px;
    font-size: 12px;
    color: var(--text-3);
    border-bottom: 2px solid transparent;
  }
  .insp-tabs button.on {
    color: var(--text);
    border-bottom-color: var(--accent);
    font-weight: var(--fw-500);
  }
  .insp-scroll {
    flex: 1;
    overflow-y: auto;
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .insp-sec {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .insp-h {
    font-size: 12px;
    font-weight: var(--fw-600);
    color: var(--text-2);
  }
  .insp-note {
    margin: 0;
    font-size: 12px;
    color: var(--text-3);
    line-height: 1.4;
  }
  .struct-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
  }
  .struct-card {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    padding: 10px 8px;
    border-radius: var(--r-md);
    border: 1.5px solid var(--hairline);
    font-size: 12px;
  }
  .struct-card.active {
    border-color: var(--accent);
    background: rgba(10, 132, 255, 0.06);
  }
  .sc-wire {
    width: 100%;
    height: 44px;
    border-radius: var(--r-xs);
    background: var(--bg-2);
    padding: 6px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .sc-wire.simple span {
    height: 6px;
    border-radius: 2px;
    background: var(--fill-2);
  }
  .sc-wire.tabbed {
    flex-direction: row;
  }
  .sc-main {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .sc-main span {
    height: 6px;
    border-radius: 2px;
    background: var(--fill-2);
  }
  .sc-side {
    width: 20px;
    border-radius: 2px;
    background: var(--fill-2);
  }
  .opt-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 13px;
    padding: 2px 0;
  }
  .check-row {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 6px 8px;
    border-radius: var(--r-xs);
    font-size: 13px;
    text-align: left;
  }
  .check-row:hover,
  .check-row.on {
    background: var(--fill);
  }
  .grow {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .prop-ctrl-row {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 3px 4px;
    border-radius: var(--r-xs);
  }
  .prop-ctrl-row:hover {
    background: var(--fill);
  }
  .prop-pick {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 13px;
    text-align: left;
  }
  .vis-mini {
    flex: none;
    padding: 2px 7px;
    border-radius: var(--r-xs);
    background: var(--fill);
    font-size: 11px;
    color: var(--text-2);
  }
  .vis-pills {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 4px;
  }
  .vis-pills button {
    padding: 6px 4px;
    border-radius: var(--r-xs);
    background: var(--fill);
    font-size: 11px;
    color: var(--text-2);
  }
  .vis-pills button.on {
    background: var(--accent);
    color: #fff;
  }
  .act-btn {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 10px;
    border-radius: var(--r-xs);
    background: var(--fill);
    font-size: 12px;
  }
  .act-btn:hover {
    background: var(--fill-2);
  }
  .step-row {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
  }
  .back-link {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 12px;
    color: var(--text-3);
  }
  .add-sec-row {
    display: flex;
    gap: 6px;
    margin-top: 6px;
  }
  .sec-inp {
    flex: 1;
    min-width: 0;
    height: 28px;
    padding: 0 8px;
    border-radius: var(--r-xs);
    border: 1px solid var(--hairline);
    background: var(--bg-2);
    color: var(--text);
    font-size: 12px;
  }
  .sec-add {
    padding: 0 10px;
    border-radius: var(--r-xs);
    background: var(--fill);
    font-size: 12px;
  }
  .rel-insp-block {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .rel-insp-top {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .compact-toggle {
    flex: none;
    padding: 3px 6px;
    border-radius: var(--r-xs);
    font-size: 11px;
    color: var(--text-3);
    background: var(--fill);
  }
  .compact-toggle.on {
    background: var(--accent);
    color: #fff;
  }
  .card-fields-box {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    padding: 8px;
    border-radius: var(--r-xs);
    background: var(--bg-2);
  }
  .cf-lbl {
    width: 100%;
    font-size: 11px;
    color: var(--text-3);
  }
  .cf-chip {
    padding: 3px 7px;
    border-radius: var(--r-xs);
    border: 1px solid var(--hairline);
    font-size: 11px;
    color: var(--text-2);
  }
  .cf-chip.on {
    border-color: var(--accent);
    color: var(--accent);
    background: rgba(10, 132, 255, 0.08);
  }
</style>
