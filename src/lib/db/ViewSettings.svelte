<script lang="ts">
  /**
   * Notion-parity View settings hub:
   * Hub -> Layout / Property visibility / Filter / Sort / Group / Conditional color /
   * Edit properties / Automations / More settings + Copy link / Source / Archived / Lock / Calendar.
   */
  import Icon from '../components/Icon.svelte';
  import Segmented from '../ui/Segmented.svelte';
  import Switch from '../ui/Switch.svelte';
  import FilterPanel from './FilterPanel.svelte';
  import SortPanel from './SortPanel.svelte';
  import AutomationsPanel from './AutomationsPanel.svelte';
  import { databases, VIEW_NAMES } from '../databases.svelte';
  import { canGroup } from './query';
  import { typeInfo } from './schema';
  import { store } from '../store.svelte';
  import { ui } from '../ui.svelte';
  import type { DbView, ViewType } from '../types';
  import { t, type TextKey } from '../i18n';
  type Label = TextKey;
  type Screen = 'hub' | 'layout' | 'props' | 'filter' | 'sort' | 'group' | 'condColor' | 'editProps' | 'automations' | 'more';
  type SubmenuKey = 'group' | 'dateProp' | 'endProp' | 'subItems' | 'template' | 'chartX' | 'chartAgg' | 'cover' | 'cardSize' | 'loadLimit';

  let { dbId, view, onclose, onswitch }: { dbId: string; view: DbView; onclose: () => void; onswitch: (viewId: string) => void } = $props();

  const LAYOUTS: { type: ViewType; icon: string; hint: Label }[] = [
    { type: 'table', icon: 'table', hint: 'dbTable.layoutHint.table' },
    { type: 'board', icon: 'board', hint: 'dbTable.layoutHint.board' },
    { type: 'gallery', icon: 'grid', hint: 'dbTable.layoutHint.gallery' },
    { type: 'list', icon: 'list', hint: 'dbTable.layoutHint.list' },
    { type: 'calendar', icon: 'calendar', hint: 'dbTable.layoutHint.calendar' },
    { type: 'chart', icon: 'chart', hint: 'dbTable.layoutHint.chart' },
    { type: 'timeline', icon: 'timeline', hint: 'dbTable.layoutHint.timeline' },
    { type: 'form', icon: 'form', hint: 'dbTable.layoutHint.form' },
  ];

  const allProps = $derived(databases.props(dbId));
  const subs = $derived(databases.subItems(dbId));
  const templates = $derived(databases.templatesOf(dbId));
  const c = $derived(view.config);
  const cards = $derived(view.type === 'board' || view.type === 'gallery' || view.type === 'list');
  const groupable = $derived(allProps.filter(canGroup));
  const dates = $derived(allProps.filter((p) => p.type === 'date' || p.type === 'created' || p.type === 'edited'));
  const numbers = $derived(allProps.filter((p) => p.type === 'number' || ((p.type === 'formula' || p.type === 'rollup') && databases.kind(dbId, p) === 'number')));
  const dbTitle = $derived(store.byId.get(dbId)?.title || 'Database');

  let screen = $state<Screen>('hub');
  let submenu = $state<SubmenuKey | null>(null);
  let newPropName = $state('');

  function set(patch: Partial<DbView['config']>) {
    if (c.locked) {
      ui.toast('View is locked');
      return;
    }
    databases.updateView(dbId, view.id, patch);
  }

  function visible(id: string): boolean {
    if (view.type === 'table') return !(c.hidden ?? []).includes(id);
    return c.shown ? c.shown.includes(id) : false;
  }

  function toggle(id: string) {
    if (view.type === 'table') {
      const hidden = c.hidden ?? [];
      set({ hidden: hidden.includes(id) ? hidden.filter((x) => x !== id) : [...hidden, id] });
    } else {
      const shown = c.shown ?? [];
      set({ shown: shown.includes(id) ? shown.filter((x) => x !== id) : [...shown, id] });
    }
  }

  const visibleCount = $derived(allProps.filter((p) => p.type !== 'title' && visible(p.id)).length);
  const filterCount = $derived((c.filters ?? []).length);
  const filterSummary = $derived.by(() => {
    if (!filterCount) return '';
    const first = c.filters![0];
    const name = allProps.find((p) => p.id === first.prop)?.name;
    return filterCount === 1 && name ? name : String(filterCount);
  });
  const sortCount = $derived((c.sorts ?? []).length);
  const propName = (id: string | null | undefined) => (id ? allProps.find((p) => p.id === id)?.name : undefined);
  const viewIcon = $derived(LAYOUTS.find((l) => l.type === view.type)?.icon ?? 'table');

  const coverLabel = $derived.by(() => {
    const v = c.cover ?? (view.type === 'gallery' ? 'page' : 'none');
    if (v === 'none') return t('dbTable.view.noPicture');
    if (v === 'page') return t('dbTable.view.firstImage');
    return propName(v) ?? t('dbTable.view.firstImage');
  });

  const sizeLabel = $derived(c.cardSize === 'small' ? 'Small' : c.cardSize === 'large' ? 'Large' : 'Medium');
  const limitLabel = $derived(c.loadLimit && c.loadLimit > 0 ? String(c.loadLimit) : 'All');

  const chartAggLabel = $derived.by(() => {
    const chart = c.chart;
    if (!chart || chart.agg === 'count') return t('dbTable.view.countRows');
    const name = propName(chart.y) ?? '';
    return chart.agg === 'sum' ? t('dbTable.view.sumOf', { name }) : t('dbTable.view.averageOf', { name });
  });

  const activeSubmenu = $derived.by((): { title: string; items: { label: string; active: boolean; pick: () => void }[] } | null => {
    if (!submenu) return null;
    if (submenu === 'group') {
      const items = [
        ...(view.type !== 'board' ? [{ label: t('dbTable.view.noGroup'), active: !c.group, pick: () => set({ group: null }) }] : []),
        ...groupable.map((p) => ({ label: p.name, active: c.group === p.id, pick: () => set({ group: p.id }) })),
      ];
      return { title: view.type === 'board' ? t('dbTable.view.columnsFrom') : t('dbTable.view.groupBy'), items };
    }
    if (submenu === 'dateProp') {
      return {
        title: view.type === 'timeline' ? t('dbTable.view.startsOn') : t('dbTable.view.showBy'),
        items: dates.map((p) => ({ label: p.name, active: c.dateProp === p.id, pick: () => set({ dateProp: p.id }) })),
      };
    }
    if (submenu === 'endProp') {
      return {
        title: t('dbTable.view.endsOn'),
        items: [
          { label: t('dbTable.view.ownEndDate'), active: !c.endProp, pick: () => set({ endProp: null }) },
          ...dates.filter((p) => p.id !== c.dateProp).map((p) => ({ label: p.name, active: c.endProp === p.id, pick: () => set({ endProp: p.id }) })),
        ],
      };
    }
    if (submenu === 'subItems') {
      return {
        title: t('dbTable.view.subItems'),
        items: [
          { label: t('dbTable.view.subItemsNested'), active: (c.subItems ?? 'nested') === 'nested', pick: () => set({ subItems: 'nested' }) },
          { label: t('dbTable.view.subItemsFlat'), active: c.subItems === 'flat', pick: () => set({ subItems: 'flat' }) },
        ],
      };
    }
    if (submenu === 'template') {
      return {
        title: t('dbTable.view.templateStart'),
        items: [
          { label: t('dbTable.view.emptyRow'), active: !c.template || !templates.some((tpl) => tpl.id === c.template), pick: () => set({ template: '' }) },
          ...templates.map((tpl) => ({
            label: store.byId.get(tpl.id)?.title || t('dbTable.view.untitledTemplate'),
            active: c.template === tpl.id,
            pick: () => set({ template: tpl.id }),
          })),
        ],
      };
    }
    if (submenu === 'chartX' && c.chart) {
      const chart = c.chart;
      return {
        title: chart.kind === 'donut' ? t('dbTable.view.slices') : t('dbTable.view.alongBottom'),
        items: [...groupable, ...dates.filter((d) => !groupable.includes(d))].map((p) => ({
          label: p.name,
          active: chart.x === p.id,
          pick: () => set({ chart: { ...chart, x: p.id } }),
        })),
      };
    }
    if (submenu === 'chartAgg' && c.chart) {
      const chart = c.chart;
      return {
        title: t('dbTable.view.measure'),
        items: [
          { label: t('dbTable.view.countRows'), active: chart.agg === 'count', pick: () => set({ chart: { ...chart, agg: 'count', y: undefined } }) },
          ...numbers.flatMap((p) => [
            { label: t('dbTable.view.sumOf', { name: p.name }), active: chart.agg === 'sum' && chart.y === p.id, pick: () => set({ chart: { ...chart, agg: 'sum', y: p.id } }) },
            { label: t('dbTable.view.averageOf', { name: p.name }), active: chart.agg === 'average' && chart.y === p.id, pick: () => set({ chart: { ...chart, agg: 'average', y: p.id } }) },
          ]),
        ],
      };
    }
    if (submenu === 'cover') {
      const cur = c.cover ?? (view.type === 'gallery' ? 'page' : 'none');
      return {
        title: t('dbTable.view.cardPicture'),
        items: [
          { label: t('dbTable.view.noPicture'), active: cur === 'none', pick: () => set({ cover: 'none' }) },
          { label: t('dbTable.view.firstImage'), active: cur === 'page', pick: () => set({ cover: 'page' }) },
          ...allProps.filter((p) => p.type === 'files').map((p) => ({ label: p.name, active: cur === p.id, pick: () => set({ cover: p.id }) })),
        ],
      };
    }
    if (submenu === 'cardSize') {
      const cur = c.cardSize ?? 'medium';
      return {
        title: t('dbTable.view.cardSize'),
        items: [
          { label: 'Small', active: cur === 'small', pick: () => set({ cardSize: 'small' }) },
          { label: 'Medium', active: cur === 'medium', pick: () => set({ cardSize: 'medium' }) },
          { label: 'Large', active: cur === 'large', pick: () => set({ cardSize: 'large' }) },
        ],
      };
    }
    if (submenu === 'loadLimit') {
      const cur = c.loadLimit ?? 0;
      return {
        title: 'Load limit',
        items: [10, 25, 50, 100, 0].map((n) => ({
          label: n === 0 ? 'All' : `${n} pages`,
          active: cur === n,
          pick: () => set({ loadLimit: n || undefined }),
        })),
      };
    }
    return null;
  });

  function copyViewLink() {
    const url = `${window.location.origin}/#db=${dbId}&view=${view.id}`;
    void navigator.clipboard?.writeText(url).catch(() => {});
    ui.toast('Link to view copied');
    onclose();
  }

  function addProp() {
    const name = newPropName.trim();
    if (!name) return;
    void databases.addProperty(dbId, name, 'text');
    newPropName = '';
  }
</script>

{#if activeSubmenu}
  <div class="settings">
    <div class="sub-head">
      <button class="back-btn" onclick={() => (submenu = null)} aria-label="Back">
        <Icon name="chevron-left" size={14} />
        <span>{activeSubmenu.title}</span>
      </button>
      <button class="close-x" onclick={onclose} aria-label="Close"><Icon name="x" size={14} /></button>
    </div>
    <div class="pop-sep"></div>
    {#each activeSubmenu.items as item (item.label)}
      <button class="pop-item" onclick={() => { item.pick(); submenu = null; }}>
        <span class="grow">{item.label}</span>
        {#if item.active}<Icon name="check" size={14} stroke={2.4} />{/if}
      </button>
    {/each}
  </div>
{:else if screen === 'hub'}
  <div class="settings">
    <div class="sub-head">
      <span class="hub-title">View settings</span>
      <button class="close-x" onclick={onclose} aria-label="Close"><Icon name="x" size={14} /></button>
    </div>
    <div class="name-row">
      <span class="view-badge"><Icon name={viewIcon} size={14} /></span>
      <input class="pop-input name" value={view.name} oninput={(e) => databases.renameView(dbId, view.id, (e.currentTarget as HTMLInputElement).value)} aria-label={t('dbTable.view.name')} />
    </div>

    <button class="pop-item" onclick={() => (screen = 'layout')}>
      <Icon name={viewIcon} size={15} /><span class="grow">Layout</span>
      <span class="val">{VIEW_NAMES[view.type]}</span><Icon name="chevron-right" size={14} />
    </button>
    <button class="pop-item" onclick={() => (screen = 'props')}>
      <Icon name="eye" size={15} /><span class="grow">Property visibility</span>
      <span class="val">{visibleCount}</span><Icon name="chevron-right" size={14} />
    </button>
    <button class="pop-item" onclick={() => (screen = 'filter')}>
      <Icon name="filter" size={15} /><span class="grow">Filter</span>
      {#if filterSummary}<span class="val">{filterSummary}</span>{/if}<Icon name="chevron-right" size={14} />
    </button>
    <button class="pop-item" onclick={() => (screen = 'sort')}>
      <Icon name="sort" size={15} /><span class="grow">Sort</span>
      {#if sortCount}<span class="val">{sortCount}</span>{/if}<Icon name="chevron-right" size={14} />
    </button>
    <button class="pop-item" onclick={() => (screen = 'group')}>
      <Icon name="board" size={15} /><span class="grow">Group</span>
      {#if c.group}<span class="val">{propName(c.group)}</span>{/if}<Icon name="chevron-right" size={14} />
    </button>
    <button class="pop-item" onclick={() => (screen = 'condColor')}>
      <Icon name="sparkles" size={15} /><span class="grow">Conditional color</span>
      <Icon name="chevron-right" size={14} />
    </button>
    <button class="pop-item" onclick={copyViewLink}>
      <Icon name="link" size={15} /><span class="grow">Copy link to view</span>
    </button>

    <div class="pop-sep"></div>
    <div class="pop-head">Data source settings</div>
    <button class="pop-item" onclick={() => { store.open(dbId); onclose(); }}>
      <Icon name="database" size={15} /><span class="grow">Source</span>
      <span class="val">{dbTitle}</span><Icon name="chevron-right" size={14} />
    </button>
    <button class="pop-item" onclick={() => (screen = 'editProps')}>
      <Icon name="list" size={15} /><span class="grow">Edit properties</span>
      <span class="val">{allProps.length}</span><Icon name="chevron-right" size={14} />
    </button>
    <button class="pop-item" onclick={() => (screen = 'automations')}>
      <Icon name="zap" size={15} /><span class="grow">Automations</span>
      <Icon name="chevron-right" size={14} />
    </button>
    <button class="pop-item" onclick={() => { ui.trashOpen = true; onclose(); }}>
      <Icon name="trash" size={15} /><span class="grow">View archived pages</span>
    </button>
    <button class="pop-item" onclick={() => (screen = 'more')}>
      <Icon name="more" size={15} /><span class="grow">More settings</span>
      <Icon name="chevron-right" size={14} />
    </button>

    <div class="pop-sep"></div>
    <div class="pop-row">
      <span class="label lock-lbl"><Icon name="lock" size={14} /> Lock views</span>
      <Switch on={!!c.locked} label="Lock views" onchange={() => databases.updateView(dbId, view.id, { locked: !c.locked })} />
    </div>
    <button class="pop-item" onclick={() => { store.go('calendar'); onclose(); }}>
      <Icon name="calendar" size={15} /><span class="grow">Manage in Calendar</span>
      <Icon name="arrow-up-right" size={14} />
    </button>
  </div>
{:else if screen === 'layout'}
  <div class="settings">
    <div class="sub-head">
      <button class="back-btn" onclick={() => (screen = 'hub')}>
        <Icon name="chevron-left" size={14} />
        <span>Layout</span>
      </button>
      <button class="close-x" onclick={onclose} aria-label="Close"><Icon name="x" size={14} /></button>
    </div>
    <div class="layouts">
      {#each LAYOUTS as l (l.type)}
        <button class="layout" class:on={view.type === l.type} onclick={() => !c.locked && void databases.changeViewType(dbId, view.id, l.type)} data-tip={t(l.hint)}>
          <Icon name={l.icon} size={18} />
          <span>{VIEW_NAMES[l.type]}</span>
        </button>
      {/each}
    </div>

    <div class="pop-row">
      <span class="label">Show data source title</span>
      <Switch on={c.showTitle !== false} label="Show data source title" onchange={() => set({ showTitle: c.showTitle === false })} />
    </div>
    {#if cards || view.type === 'table'}
      <div class="pop-row">
        <span class="label">Show page icon</span>
        <Switch on={c.showIcon !== false} label="Show page icon" onchange={() => set({ showIcon: c.showIcon === false })} />
      </div>
    {/if}
    {#if view.type === 'table'}
      <div class="pop-row">
        <span class="label">{t('dbTable.view.wrap')}</span>
        <Switch on={!!c.wrap} label={t('dbTable.view.wrap')} onchange={() => set({ wrap: !c.wrap })} />
      </div>
      <div class="pop-row">
        <span class="label">{t('dbTable.view.newRows')}</span>
        <Segmented
          label={t('dbTable.view.newRows')}
          value={c.newRows ?? 'bottom'}
          options={[
            { value: 'bottom', label: t('dbTable.view.newRowsBottom') },
            { value: 'top', label: t('dbTable.view.newRowsTop') },
          ]}
          onchange={(v) => set({ newRows: v as 'top' | 'bottom' })}
        />
      </div>
    {/if}
    {#if view.type === 'calendar' || view.type === 'timeline'}
      <button class="pop-item" onclick={() => (submenu = 'dateProp')}>
        <span class="grow label">{view.type === 'timeline' ? t('dbTable.view.startsOn') : t('dbTable.view.showBy')}</span>
        <span class="val">{propName(c.dateProp) ?? 'Select'}</span><Icon name="chevron-right" size={14} />
      </button>
    {/if}
    {#if view.type === 'timeline'}
      <button class="pop-item" onclick={() => (submenu = 'endProp')}>
        <span class="grow label">{t('dbTable.view.endsOn')}</span>
        <span class="val">{propName(c.endProp) ?? t('dbTable.view.ownEndDate')}</span><Icon name="chevron-right" size={14} />
      </button>
      <div class="pop-row">
        <span class="label">{t('dbTable.view.titleList')}</span>
        <Switch on={c.showTable !== false} label={t('dbTable.view.titleList')} onchange={() => set({ showTable: c.showTable === false })} />
      </div>
    {/if}
    {#if view.type === 'chart' && c.chart}
      {@const chart = c.chart}
      <div class="pop-row">
        <span class="label">{t('dbTable.view.chart')}</span>
        <Segmented
          label={t('dbTable.view.chartType')}
          iconOnly
          value={chart.kind}
          options={[
            { value: 'bar', label: t('dbTable.view.chartBars'), icon: 'chart' },
            { value: 'donut', label: t('dbTable.view.chartDonut'), icon: 'donut' },
            { value: 'line', label: t('dbTable.view.chartLine'), icon: 'line-chart' },
          ]}
          onchange={(k) => set({ chart: { ...chart, kind: k as 'bar' | 'donut' | 'line' } })}
        />
      </div>
      <button class="pop-item" onclick={() => (submenu = 'chartX')}>
        <span class="grow label">{chart.kind === 'donut' ? t('dbTable.view.slices') : t('dbTable.view.alongBottom')}</span>
        <span class="val">{propName(chart.x) ?? 'Select'}</span><Icon name="chevron-right" size={14} />
      </button>
      <button class="pop-item" onclick={() => (submenu = 'chartAgg')}>
        <span class="grow label">{t('dbTable.view.measure')}</span>
        <span class="val">{chartAggLabel}</span><Icon name="chevron-right" size={14} />
      </button>
    {/if}
    <button class="pop-item" onclick={() => (submenu = 'loadLimit')}>
      <span class="grow label">Load limit</span>
      <span class="val">{limitLabel}</span><Icon name="chevron-right" size={14} />
    </button>
    {#if view.type === 'gallery' || view.type === 'board'}
      <div class="pop-sep"></div>
      <button class="pop-item" onclick={() => (submenu = 'cover')}>
        <span class="grow label">{t('dbTable.view.cardPicture')}</span>
        <span class="val">{coverLabel}</span><Icon name="chevron-right" size={14} />
      </button>
      <button class="pop-item" onclick={() => (submenu = 'cardSize')}>
        <span class="grow label">{t('dbTable.view.cardSize')}</span>
        <span class="val">{sizeLabel}</span><Icon name="chevron-right" size={14} />
      </button>
      <div class="pop-row">
        <span class="label">Fit media</span>
        <Switch on={!!c.fitMedia} label="Fit media" onchange={() => set({ fitMedia: !c.fitMedia })} />
      </div>
      <div class="card-layout-box">
        <div class="card-layout-title">Card layout</div>
        <div class="card-layout-grid">
          <button class="cl-card" class:on={c.cardLayout === 'compact'} onclick={() => set({ cardLayout: 'compact' })}>
            <div class="cl-preview">
              <span class="cl-dot"></span>
              <span class="cl-pills"><span></span><span></span><span></span></span>
            </div>
            <span>Compact</span>
          </button>
          <button class="cl-card" class:on={(c.cardLayout ?? 'list') === 'list'} onclick={() => set({ cardLayout: 'list' })}>
            <div class="cl-preview list">
              <span class="cl-dot"></span>
              <span class="cl-line"></span>
              <span class="cl-line short"></span>
            </div>
            <span>List</span>
          </button>
        </div>
      </div>
    {/if}
  </div>
{:else if screen === 'props'}
  <div class="settings">
    <div class="sub-head">
      <button class="back-btn" onclick={() => (screen = 'hub')}>
        <Icon name="chevron-left" size={14} />
        <span>Property visibility</span>
      </button>
      <button class="close-x" onclick={onclose} aria-label="Close"><Icon name="x" size={14} /></button>
    </div>
    <div class="pop-head">
      <span>{view.type === 'table' ? t('dbTable.view.columns') : t('dbTable.view.onEachCard')}</span>
      {#if cards && c.shown}<button class="link" onclick={() => set({ shown: undefined })}>{t('dbTable.view.automatic')}</button>{/if}
    </div>
    {#if cards && !c.shown}<p class="note">{t('dbTable.view.automaticNote')}</p>{/if}
    {#each allProps as p (p.id)}
      {#if p.type !== 'title'}
        <button class="pop-item" onclick={() => toggle(p.id)}>
          <Icon name={typeInfo(p.type).icon} size={14} />
          <span class="grow">{p.name}</span>
          <Icon name={visible(p.id) ? 'eye' : 'eye-off'} size={14} />
        </button>
      {/if}
    {/each}
  </div>
{:else if screen === 'filter'}
  <div class="settings">
    <div class="sub-head">
      <button class="back-btn" onclick={() => (screen = 'hub')}>
        <Icon name="chevron-left" size={14} />
        <span>Filter</span>
      </button>
      <button class="close-x" onclick={onclose} aria-label="Close"><Icon name="x" size={14} /></button>
    </div>
    <FilterPanel {dbId} {view} />
  </div>
{:else if screen === 'sort'}
  <div class="settings">
    <div class="sub-head">
      <button class="back-btn" onclick={() => (screen = 'hub')}>
        <Icon name="chevron-left" size={14} />
        <span>Sort</span>
      </button>
      <button class="close-x" onclick={onclose} aria-label="Close"><Icon name="x" size={14} /></button>
    </div>
    <SortPanel {dbId} {view} />
  </div>
{:else if screen === 'group'}
  <div class="settings">
    <div class="sub-head">
      <button class="back-btn" onclick={() => (screen = 'hub')}>
        <Icon name="chevron-left" size={14} />
        <span>Group</span>
      </button>
      <button class="close-x" onclick={onclose} aria-label="Close"><Icon name="x" size={14} /></button>
    </div>
    <button class="pop-item" onclick={() => (submenu = 'group')}>
      <span class="grow label">Group by</span>
      <span class="val">{propName(c.group) ?? t('dbTable.view.noGroup')}</span><Icon name="chevron-right" size={14} />
    </button>
    {#if c.group}
      <div class="pop-row">
        <span class="label">{t('dbTable.view.hideEmptyGroups')}</span>
        <Switch on={!!c.hideEmptyGroups} label={t('dbTable.view.hideEmptyGroups')} onchange={() => set({ hideEmptyGroups: !c.hideEmptyGroups })} />
      </div>
    {/if}
  </div>
{:else if screen === 'condColor'}
  <div class="settings">
    <div class="sub-head">
      <button class="back-btn" onclick={() => (screen = 'hub')}>
        <Icon name="chevron-left" size={14} />
        <span>Conditional color</span>
      </button>
      <button class="close-x" onclick={onclose} aria-label="Close"><Icon name="x" size={14} /></button>
    </div>
    <p class="note">Color rows by Select or Status properties in Table, Board, and Gallery views.</p>
    {#each allProps.filter((p) => p.type === 'select' || p.type === 'status') as p (p.id)}
      <button class="pop-item" onclick={() => { set({ group: p.id }); screen = 'hub'; }}>
        <Icon name={typeInfo(p.type).icon} size={14} /><span class="grow">{p.name}</span>
        {#if c.group === p.id}<Icon name="check" size={14} />{/if}
      </button>
    {:else}
      <p class="note">No Select or Status properties yet.</p>
    {/each}
  </div>
{:else if screen === 'editProps'}
  <div class="settings">
    <div class="sub-head">
      <button class="back-btn" onclick={() => (screen = 'hub')}>
        <Icon name="chevron-left" size={14} />
        <span>Edit properties</span>
      </button>
      <button class="close-x" onclick={onclose} aria-label="Close"><Icon name="x" size={14} /></button>
    </div>
    {#each allProps as p (p.id)}
      <div class="pop-row">
        <Icon name={typeInfo(p.type).icon} size={14} />
        <span class="grow prop-name">{p.name}</span>
        <span class="val">{p.type}</span>
        {#if p.type !== 'title'}
          <button class="icon-btn" onclick={() => void databases.deleteProperty(dbId, p.id)} aria-label="Delete property"><Icon name="trash" size={13} /></button>
        {/if}
      </div>
    {/each}
    <div class="pop-sep"></div>
    <div class="add-prop">
      <input class="pop-input small" placeholder="New property name..." bind:value={newPropName} onkeydown={(e) => e.key === 'Enter' && addProp()} />
      <button class="btn small raised" onclick={addProp} disabled={!newPropName.trim()}>Add</button>
    </div>
  </div>
{:else if screen === 'automations'}
  <div class="settings">
    <div class="sub-head">
      <button class="back-btn" onclick={() => (screen = 'hub')}>
        <Icon name="chevron-left" size={14} />
        <span>Automations</span>
      </button>
      <button class="close-x" onclick={onclose} aria-label="Close"><Icon name="x" size={14} /></button>
    </div>
    <AutomationsPanel {dbId} />
  </div>
{:else if screen === 'more'}
  <div class="settings">
    <div class="sub-head">
      <button class="back-btn" onclick={() => (screen = 'hub')}>
        <Icon name="chevron-left" size={14} />
        <span>More settings</span>
      </button>
      <button class="close-x" onclick={onclose} aria-label="Close"><Icon name="x" size={14} /></button>
    </div>
    {#if view.type === 'table' || view.type === 'list'}
      {#if subs}
        <button class="pop-item" onclick={() => (submenu = 'subItems')}>
          <span class="grow label">{t('dbTable.view.subItems')}</span>
          <span class="val">{c.subItems === 'flat' ? t('dbTable.view.subItemsFlat') : t('dbTable.view.subItemsNested')}</span>
          <Icon name="chevron-right" size={14} />
        </button>
        <button class="pop-item" onclick={() => void databases.disableSubItems(dbId)}>
          <Icon name="x" size={14} /><span class="grow">{t('dbTable.view.turnOffSubItems')}</span>
        </button>
      {:else}
        <div class="pop-row">
          <span class="label">{t('dbTable.view.subItems')}</span>
          <button class="btn small raised" onclick={() => void databases.enableSubItems(dbId)}><Icon name="list-tree" size={13} /> {t('dbTable.view.turnOnSubItems')}</button>
        </div>
      {/if}
    {/if}
    {#if view.type !== 'chart' && templates.length}
      <button class="pop-item" onclick={() => (submenu = 'template')}>
        <span class="grow label">{t('dbTable.view.templateStart')}</span>
        <span class="val">{(c.template && store.byId.get(c.template)?.title) || t('dbTable.view.emptyRow')}</span>
        <Icon name="chevron-right" size={14} />
      </button>
    {/if}
    <button class="pop-item" onclick={() => { void databases.exportCsv(dbId, view.id); onclose(); }}>
      <Icon name="download" size={15} /><span class="grow">{t('dbTable.view.exportCsv')}</span><span class="hint">{t('dbTable.view.opensInExcel')}</span>
    </button>
    <button class="pop-item" onclick={async () => { const v = await databases.duplicateView(dbId, view.id); if (v) onswitch(v.id); onclose(); }}>
      <Icon name="copy" size={15} /><span class="grow">{t('dbTable.view.duplicate')}</span>
    </button>
    <button class="pop-item danger" disabled={databases.views(dbId).length < 2} onclick={() => { void databases.deleteView(dbId, view.id); onclose(); }}>
      <Icon name="trash" size={15} /><span class="grow">{t('dbTable.deleteView')}</span>
    </button>
  </div>
{/if}

<style>
  .settings {
    display: flex;
    flex-direction: column;
  }
  .sub-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 2px 2px 4px;
  }
  .hub-title {
    padding: 4px 6px;
    font-size: var(--fs-ui);
    font-weight: var(--fw-600);
    color: var(--text-2);
  }
  .close-x {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: 50%;
    color: var(--text-3);
  }
  .close-x:hover {
    background: var(--fill);
    color: var(--text);
  }
  .name-row {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 4px 6px;
  }
  .view-badge {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: var(--r-sm);
    background: var(--fill);
    color: var(--text-2);
    flex: none;
  }
  .name {
    flex: 1;
    min-width: 0;
  }
  .back-btn {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 6px;
    border-radius: var(--r-sm);
    font-size: var(--fs-body-ui);
    font-weight: var(--fw-600);
    color: var(--text);
    text-align: left;
  }
  .back-btn:hover {
    background: var(--fill);
  }
  .val {
    font-size: var(--fs-ui);
    color: var(--text-3);
    max-width: 120px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .lock-lbl {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .prop-name {
    font-size: var(--fs-ui);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .add-prop {
    display: flex;
    gap: 6px;
    padding: 4px 4px 2px;
  }
  .add-prop input {
    flex: 1;
    min-width: 0;
  }
  .layouts {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 4px;
    padding: 0 4px 6px;
  }
  .layout {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    padding: 8px 4px 6px;
    border-radius: var(--r-sm);
    font-size: var(--fs-footnote);
    color: var(--text-2);
    box-shadow: inset 0 0 0 1px var(--hairline);
    transition:
      background-color var(--dur-fast) var(--ease),
      box-shadow var(--dur-fast) var(--ease);
  }
  .layout:hover {
    background: var(--fill);
  }
  .layout.on {
    color: var(--text);
    background: var(--fill);
    box-shadow: inset 0 0 0 1.5px var(--accent);
    font-weight: var(--fw-550);
  }
  .card-layout-box {
    margin: 4px 4px 6px;
    padding: 8px;
    border-radius: var(--r-md);
    background: var(--fill-soft, rgba(255, 255, 255, 0.03));
    box-shadow: inset 0 0 0 1px var(--hairline);
  }
  .card-layout-title {
    text-align: center;
    font-size: var(--fs-footnote);
    color: var(--text-2);
    margin-bottom: 6px;
  }
  .card-layout-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
  }
  .cl-card {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 5px;
    padding: 6px;
    border-radius: var(--r-sm);
    font-size: var(--fs-footnote);
    color: var(--text-2);
    box-shadow: inset 0 0 0 1px var(--hairline);
  }
  .cl-card:hover {
    background: var(--fill);
  }
  .cl-card.on {
    color: var(--text);
    box-shadow: inset 0 0 0 1.5px var(--accent);
    background: color-mix(in srgb, var(--accent) 10%, transparent);
  }
  .cl-preview {
    width: 100%;
    height: 36px;
    border-radius: var(--r-xs);
    background: var(--bg-2);
    padding: 6px;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .cl-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--text-3);
  }
  .cl-card.on .cl-dot {
    background: var(--accent);
  }
  .cl-pills {
    display: flex;
    gap: 4px;
  }
  .cl-pills span {
    height: 4px;
    flex: 1;
    border-radius: 2px;
    background: var(--text-3);
    opacity: 0.5;
  }
  .cl-line {
    height: 4px;
    width: 80%;
    border-radius: 2px;
    background: var(--text-3);
    opacity: 0.5;
  }
  .cl-line.short {
    width: 55%;
  }
  .note {
    margin: 0 8px 4px;
    font-size: var(--fs-footnote);
    line-height: 1.4;
    color: var(--text-3);
  }
  .link {
    font-size: var(--fs-caption);
    color: var(--text-2);
  }
  .link:hover {
    color: var(--text);
  }
</style>
