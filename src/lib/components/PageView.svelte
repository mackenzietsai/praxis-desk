<script lang="ts">
  import PageIcon from './PageIcon.svelte';
  import { onMount, tick } from 'svelte';
  import Icon from './Icon.svelte';
  import Editor from '../editor/Editor.svelte';
  import TagRow from '../ui/TagRow.svelte';
  import RowProperties from '../db/RowProperties.svelte';
  import Value from '../db/Value.svelte';
  import CellEditor from '../db/CellEditor.svelte';
  import PropertyMenu from '../db/PropertyMenu.svelte';
  import { docOf } from '../page-actions';
  import { typeInfo } from '../db/schema';
  import { databases } from '../databases.svelte';
  import { api, fileUrl, normalizeFileUrl } from '../api';
  import { randomIcon } from '../page-icon';
  import { store } from '../store.svelte';
  import { ui } from '../ui.svelte';
  import { STARTERS, type Starter } from '../editor/starters';
  import type { JSONContent } from '@tiptap/core';
  import type { Page } from '../types';
  import { syncState } from '../sync/state.svelte';
  import { t } from '../i18n';
  import { fmt } from '../i18n/format';

  let { page, onstats }: { page: Page; onstats?: (words: number) => void } = $props();

  // A database row opened on its own (from search or a link) brings its
  // database's rows, for its properties.
  $effect(() => {
    const db = databases.dbOf(page.id);
    if (db && !databases.ready(db)) void databases.ensure([db]);
  });

  // Live metadata (title/icon/width) comes from the store, content from `page`.
  const meta = $derived(store.byId.get(page.id));
  const pageCover = $derived.by(() => {
    const src = meta?.cover || databases.rows[page.id]?.cover;
    return src ? normalizeFileUrl(src) : null;
  });
  let coverPos = $state(50);
  $effect(() => {
    coverPos = meta?.coverPos ?? 50;
  });
  let repositioning = $state(false);
  let dragStartY = 0;
  let dragStartPos = 50;

  let backlinkIds = $state<string[]>([]);
  let showBacklinks = $state(false);
  let backlinkQuery = $state('');
  $effect(() => {
    const target = page.id;
    let cancelled = false;
    showBacklinks = false;
    void store
      .flush()
      .then(() => api.backlinks(target))
      .then((list) => !cancelled && (backlinkIds = list))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  });
  const backlinkPages = $derived(
    backlinkIds
      .map((pid) => store.byId.get(pid))
      .filter((p): p is NonNullable<typeof p> => !!p && !p.deletedAt),
  );
  const filteredBacklinks = $derived(
    backlinkQuery.trim()
      ? backlinkPages.filter((b) => (b.title || '').toLowerCase().includes(backlinkQuery.trim().toLowerCase()))
      : backlinkPages,
  );
  function pathOf(pid: string) {
    return store
      .ancestors(pid)
      .map((a) => a.title || t('common.untitled'))
      .join(' / ');
  }
  let titleEl: HTMLHeadingElement;
  let editor = $state<{ focusStart(): void; focusEnd(): void; start(content: JSONContent[]): void; insertDatabase(id: string): void }>();
  /** The body is empty: offer ways to start it. */
  let empty = $state(false);
  let activeRowTab = $state('content');

  const row = $derived(databases.rows[page.id]);
  const dbId = $derived(row?.dbId ?? '');
  const layout = $derived(dbId ? (databases.schemas[dbId]?.pageLayout ?? {}) : {});
  const structure = $derived(layout.structure ?? 'simple');
  const dbTemplates = $derived(dbId && layout.databaseTemplates !== false ? databases.templatesOf(dbId) : []);
  const panelPropIds = $derived(structure === 'tabbed' ? (layout.panel ?? []) : []);
  const panelProps = $derived(
    dbId
      ? panelPropIds.map((id) => databases.prop(dbId, id)).filter((p): p is NonNullable<typeof p> => !!p && p.type !== 'title')
      : [],
  );
  let sideOpen = $state(true);
  let sideEdit = $state<{ prop: NonNullable<ReturnType<typeof databases.prop>>; el: Element } | null>(null);
  let sideMenu = $state<{ prop: NonNullable<ReturnType<typeof databases.prop>>; el: Element } | null>(null);

  $effect(() => {
    void page.id;
    sideOpen = layout.panelOpen !== false;
    activeRowTab = 'content';
    sideEdit = null;
    sideMenu = null;
  });

  async function applyRowTemplate(templateId: string) {
    if (!row) return;
    const raw = await databases.applyTemplateToRow(row.id, templateId);
    const parsed = docOf(raw);
    if (parsed.content?.length) editor?.start(parsed.content as JSONContent[]);
  }

  function useStarter(s: Starter) {
    // A page with no name yet takes the starter's.
    if (!meta?.title.trim()) {
      const title = s.title(fmt.date(new Date(), { month: 'short', day: 'numeric' }));
      titleEl.textContent = title;
      store.update(page.id, { title, ...(meta?.icon ? {} : { icon: s.icon }) });
    }
    editor?.start(s.content());
  }

  function startDatabase() {
    ui.newDatabase = { parentId: page.id, onCreated: (id) => editor?.insertDatabase(id) };
  }

  onMount(() => {
    titleEl.textContent = page.title;
  });

  // A title changed elsewhere (someone on a shared page) shows here, unless
  // it's being typed in this one.
  $effect(() => {
    const title = meta?.title;
    if (title === undefined || !titleEl || document.activeElement === titleEl) return;
    if ((titleEl.textContent ?? '') !== title) titleEl.textContent = title;
  });

  // Focus the title when a page is created or "Rename" is chosen.
  $effect(() => {
    if (ui.focusTitle !== page.id) return;
    ui.focusTitle = null;
    void tick().then(() => {
      titleEl?.focus();
      const sel = window.getSelection();
      sel?.selectAllChildren(titleEl);
      if (!titleEl.textContent) sel?.collapseToEnd();
    });
  });

  function onTitleInput() {
    // Chromium leaves a <br> behind when everything is deleted.
    if (titleEl.textContent === '' && titleEl.innerHTML !== '') titleEl.innerHTML = '';
    store.update(page.id, { title: (titleEl.textContent ?? '').replace(/\s+/g, ' ') });
  }

  function onTitleKey(e: KeyboardEvent) {
    if (e.key === 'Enter') {
      e.preventDefault();
      editor?.focusStart();
      return;
    }
    if (e.key === 'ArrowDown') {
      const sel = window.getSelection();
      const atEnd = sel?.isCollapsed && sel.focusOffset === (sel.focusNode?.textContent?.length ?? 0);
      if (atEnd || !titleEl.textContent) {
        e.preventDefault();
        editor?.focusStart();
      }
    }
  }

  function pickIcon(e: MouseEvent) {
    ui.pickIcon(
      e.currentTarget as Element,
      (emoji) => store.update(page.id, { icon: emoji }, { immediate: true }),
      () => store.update(page.id, { icon: '' }, { immediate: true }),
      store.byId.get(page.id)?.icon,
    );
  }

  function setCoverUrl(url: string | null) {
    void store.update(page.id, { cover: url ?? '' }, { immediate: true });
    if (databases.rows[page.id]) void databases.setCover(page.id, url);
  }

  const COVER_PRESETS = [
    { label: 'Night Skyline', url: 'https://images.unsplash.com/photo-1519501025264-65ba15a82390?w=1600&q=80' },
    { label: 'Dark Mountains', url: 'https://images.unsplash.com/photo-1506744038136-46273834b3fb?w=1600&q=80' },
    { label: 'Warm Sunset', url: 'https://images.unsplash.com/photo-1495616811223-4d98c6e9c869?w=1600&q=80' },
    { label: 'Minimal Architecture', url: 'https://images.unsplash.com/photo-1513694203232-719a280e022f?w=1600&q=80' },
  ];

  function pickCover(e: MouseEvent) {
    const anchor = e.currentTarget as Element;
    ui.openMenuAt(anchor, [
      {
        label: 'Upload image',
        icon: 'upload',
        action: () =>
          ui.pickFile(
            anchor,
            (files) => {
              const img = files.find((f) => f.mime.startsWith('image/')) ?? files[0];
              if (img) setCoverUrl(fileUrl(img.stored));
            },
            { multiple: false },
          ),
      },
      {
        label: 'Link (paste image URL)',
        icon: 'link',
        action: () => {
          const url = window.prompt('Paste cover image URL:')?.trim();
          if (url) setCoverUrl(url);
        },
      },
      { separator: true },
      { header: 'Gallery presets' },
      ...COVER_PRESETS.map((c) => ({
        label: c.label,
        icon: 'image',
        action: () => setCoverUrl(c.url),
      })),
    ]);
  }

  function startReposition(e: MouseEvent) {
    if (!repositioning) return;
    dragStartY = e.clientY;
    dragStartPos = coverPos;
    const onMove = (ev: MouseEvent) => {
      const dy = ev.clientY - dragStartY;
      coverPos = Math.max(0, Math.min(100, Math.round(dragStartPos - dy * 0.4)));
    };
    const onUp = () => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
    };
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
  }

  function savePosition() {
    repositioning = false;
    void store.update(page.id, { coverPos }, { immediate: true });
  }

  // Clicking the empty area under the content puts the caret at the end.
  function onTailClick() {
    editor?.focusEnd();
  }
</script>

<div class="page-layout-wrap" class:has-panel={panelProps.length > 0 && sideOpen}>
<article class="page" class:full={meta?.fullWidth || layout.fullWidth}>
  {#if pageCover}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="page-cover" class:repositioning onmousedown={startReposition}>
      <img src={pageCover} alt="" loading="lazy" draggable="false" style:object-position="50% {coverPos}%" />
      {#if repositioning}
        <div class="reposition-hint">Drag image to reposition</div>
        <div class="cover-bar">
          <button class="cover-seg" onclick={savePosition}>Save position</button>
          <button class="cover-seg" onclick={() => { repositioning = false; coverPos = meta?.coverPos ?? 50; }}>Cancel</button>
        </div>
      {:else}
        <div class="cover-bar">
          <button class="cover-seg" onclick={() => ui.toast('AI cover generation coming soon')} data-tip="Generate cover (coming soon)">
            <Icon name="sparkles" size={13} /> Generate
          </button>
          <button class="cover-seg" onclick={pickCover}>Change</button>
          <button class="cover-seg" onclick={() => (repositioning = true)}>Reposition</button>
          <button
            class="cover-seg"
            onclick={() => {
              void store.update(page.id, { cover: '' }, { immediate: true });
              if (databases.rows[page.id]) void databases.setCover(page.id, null);
            }}
            aria-label="Remove cover"
            data-tip="Remove cover"
          >
            <Icon name="x" size={13} />
          </button>
        </div>
      {/if}
    </div>
  {/if}
  <div class="head" class:has-icon={!!meta?.icon} class:has-cover={!!pageCover} class:has-backlinks={backlinkPages.length > 0}>
    {#if meta?.icon}
      <button class="page-icon" onclick={pickIcon} data-tip={t('pages.head.changeIcon')}><PageIcon icon={meta.icon} /></button>
    {/if}
    <div class="head-tools" class:always-show={empty}>
      {#if backlinkPages.length > 0}
        <div class="backlinks-wrap">
          <button class="tool backlink-btn" onclick={() => (showBacklinks = !showBacklinks)}>
            <Icon name="backlink" size={14} />
            {backlinkPages.length} {backlinkPages.length === 1 ? 'backlink' : 'backlinks'}
          </button>
          {#if showBacklinks}
            <div class="backlinks-pop popover">
              <div class="bl-head">Linked to this page</div>
              {#if backlinkPages.length > 4}
                <input class="pop-input small bl-search" bind:value={backlinkQuery} placeholder="Search backlinks..." aria-label="Search backlinks" />
              {/if}
              {#each filteredBacklinks as bp (bp.id)}
                <button class="pop-item bl-row" onclick={() => { showBacklinks = false; store.open(bp.id); }}>
                  <Icon name="backlink" size={13} />
                  <span class="bl-ico">{#if bp.icon}<PageIcon icon={bp.icon} />{:else}<Icon name={store.defaultIcon(bp)} size={14} />{/if}</span>
                  <span class="bl-title">{bp.title || t('common.untitled')}</span>
                  {#if pathOf(bp.id)}<span class="bl-path">{pathOf(bp.id)}</span>{/if}
                </button>
              {/each}
            </div>
          {/if}
        </div>
      {/if}
      {#if !meta?.icon}
        <button class="tool" onclick={() => store.update(page.id, { icon: randomIcon() }, { immediate: true })}>
          <Icon name="smile" size={15} />
          {t('pages.head.addIcon')}
        </button>
      {/if}
      {#if !pageCover}
        <button class="tool" onclick={pickCover}>
          <Icon name="image" size={15} />
          Add cover
        </button>
      {/if}
      {#if !meta?.tags.length}
        <button class="tool" onclick={(e) => ui.pickTags(e.currentTarget as Element, 'pages', page.id)}>
          <Icon name="tag" size={15} />
          {t('pages.head.addTag')}
        </button>
      {/if}
    </div>
    <!-- svelte-ignore a11y_missing_content (filled imperatively to keep the caret stable) -->
    <h1
      class="title"
      bind:this={titleEl}
      contenteditable="plaintext-only"
      spellcheck="false"
      data-placeholder={t('common.untitled')}
      oninput={onTitleInput}
      onkeydown={onTitleKey}
    ></h1>
  </div>

  {#if meta?.tags.length}
    <div class="page-tags"><TagRow table="pages" id={page.id} /></div>
  {/if}

  {#if databases.rows[page.id]}
    <RowProperties
      rowId={page.id}
      bind:activeTab={activeRowTab}
      showSideToggle={panelProps.length > 0}
      {sideOpen}
      onToggleSide={() => (sideOpen = !sideOpen)}
    />
  {/if}

  <!-- Sync's documents becoming ready (or going away) builds the editor again -->
  {#if activeRowTab === 'content'}
    {#key syncState.generation}
      <Editor bind:this={editor} {page} {onstats} onempty={(e) => (empty = e)} />
    {/key}

    {#if empty && row && dbTemplates.length > 0}
      <div class="starters db-tpls" aria-label="Database templates">
        <span class="starters-label">Templates:</span>
        {#each dbTemplates.slice(0, 8) as tpl (tpl.id)}
          {@const tp = store.byId.get(tpl.id)}
          <button class="starter" onclick={() => void applyRowTemplate(tpl.id)}>
            {#if tp?.icon}<span class="starter-icon"><PageIcon icon={tp.icon} /></span>{:else}<Icon name="template" size={13} />{/if}
            <span>{tp?.title || t('common.untitled')}</span>
          </button>
        {/each}
        <button class="starter" onclick={() => void databases.newTemplate(dbId)}>
          <Icon name="plus" size={13} />
          <span>New template</span>
        </button>
      </div>
    {:else if empty}
      <div class="starters" aria-label={t('pages.starters.region')}>
        <span class="starters-label">{t('pages.starters.startWith')}</span>
        {#each STARTERS as s (s.key)}
          <button class="starter" onclick={() => useStarter(s)} data-tip={s.hint}><span class="starter-icon"><PageIcon icon={s.icon} /></span>{s.label}</button>
        {/each}
        <button class="starter" onclick={startDatabase} data-tip={t('pages.starters.databaseHint')}><Icon name="database" size={14} />{t('pages.starters.database')}</button>
      </div>
    {/if}
  {/if}

  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="tail" onclick={onTailClick}></div>
</article>

{#if row && panelProps.length > 0 && sideOpen}
  <aside class="page-side-panel" aria-label="Property panel">
    <div class="side-panel-head">
      <span>Details</span>
      <button type="button" class="side-close" onclick={() => (sideOpen = false)} title="Collapse panel">
        <Icon name="chevrons-left" size={13} />
      </button>
    </div>
    {#each panelProps as sp (sp.id)}
      <div class="side-prop-row">
        <button
          type="button"
          class="side-prop-name"
          onclick={(e) => (sideMenu = { prop: sp, el: e.currentTarget as Element })}
          oncontextmenu={(e) => { e.preventDefault(); sideMenu = { prop: sp, el: e.currentTarget as Element }; }}
        >
          <Icon name={typeInfo(sp.type).icon} size={13} />
          <span>{sp.name}</span>
        </button>
        <button
          type="button"
          class="side-prop-val"
          onclick={(e) => (sideEdit = { prop: sp, el: e.currentTarget as Element })}
        >
          <Value {dbId} {row} prop={sp} />
          {#if row.cells[sp.id] === undefined || row.cells[sp.id] === null || row.cells[sp.id] === '' || (Array.isArray(row.cells[sp.id]) && (row.cells[sp.id] as unknown[]).length === 0)}
            <span class="empty-val">Empty</span>
          {/if}
        </button>
      </div>
    {/each}
  </aside>
{/if}
</div>

{#if sideEdit && row}
  <CellEditor {dbId} {row} prop={sideEdit.prop} anchor={sideEdit.el} onclose={() => (sideEdit = null)} />
{/if}
{#if sideMenu}
  <PropertyMenu {dbId} prop={sideMenu.prop} anchor={sideMenu.el} onclose={() => (sideMenu = null)} />
{/if}

<style>
  .page-layout-wrap {
    display: flex;
    align-items: flex-start;
    width: 100%;
    min-height: 100%;
  }
  .page {
    flex: 1;
    min-width: 0;
    width: 100%;
    max-width: calc(var(--page-width) + 2 * var(--page-pad));
    margin: 0 auto;
    padding: 0 var(--page-pad);
  }
  .page.full {
    max-width: none;
  }
  .page-cover {
    position: relative;
    margin: 0 calc(var(--page-pad) * -1) 0;
    height: 210px;
    overflow: hidden;
    background: var(--bg-2);
  }
  .page-cover.repositioning {
    cursor: ns-resize;
  }
  .page-cover img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .reposition-hint {
    position: absolute;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    padding: 4px 12px;
    border-radius: var(--r-sm);
    background: rgba(0, 0, 0, 0.58);
    color: #fff;
    font-size: var(--fs-footnote);
    pointer-events: none;
  }
  .cover-bar {
    position: absolute;
    right: 16px;
    top: 12px;
    display: inline-flex;
    align-items: center;
    border-radius: var(--r-sm);
    background: var(--material-strong);
    box-shadow: 0 0 0 0.5px var(--hairline);
    overflow: hidden;
    opacity: 0;
    transition: opacity var(--dur-fast) var(--ease);
  }
  .page-cover:hover .cover-bar,
  .page-cover.repositioning .cover-bar {
    opacity: 1;
  }
  .cover-seg {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 26px;
    padding: 0 10px;
    font-size: var(--fs-footnote);
    font-weight: var(--fw-500);
    color: var(--text-2);
    border-right: 0.5px solid var(--hairline);
  }
  .cover-seg:last-child {
    border-right: none;
  }
  .cover-seg:hover {
    background: var(--fill);
    color: var(--text);
  }
  .head {
    position: relative;
    padding-top: 56px;
  }
  .head.has-cover {
    padding-top: 20px;
  }
  .head.has-cover.has-icon {
    padding-top: 0;
  }
  .head.has-cover.has-icon .page-icon {
    margin-top: -39px;
    background: transparent;
  }
  .head.has-cover.has-icon .page-icon:hover {
    background: var(--fill);
  }
  .head.has-icon {
    padding-top: 36px;
  }
  .head-tools {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px;
    margin: 0 0 6px -8px;
    opacity: 0;
    transition: opacity var(--dur) var(--ease);
  }
  .head:hover .head-tools,
  .head-tools.always-show,
  .head-tools:focus-within {
    opacity: 1;
  }
  .backlinks-wrap {
    position: relative;
  }
  .backlinks-pop {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    z-index: 90;
    width: 460px;
    max-width: calc(100vw - 32px);
    max-height: 360px;
    overflow-y: auto;
    padding: 6px;
  }
  .bl-head {
    padding: 4px 8px 6px;
    font-size: var(--fs-footnote);
    color: var(--text-3);
    font-weight: var(--fw-500);
  }
  .bl-search {
    width: calc(100% - 8px);
    margin: 0 4px 6px;
  }
  .bl-row {
    gap: 8px;
  }
  .bl-ico {
    display: inline-flex;
    align-items: center;
    flex: none;
  }
  .bl-title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-align: left;
  }
  .bl-path {
    font-size: var(--fs-footnote);
    color: var(--text-3);
    max-width: 160px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .page-tags {
    margin: -2px 0 16px;
  }
  .page-icon {
    display: grid;
    place-items: center;
    width: 78px;
    height: 78px;
    margin: 0 0 10px -4px;
    font-size: 70px;
    line-height: 1;
    background: transparent;
    border-radius: var(--r-md);
    transition:
      background-color var(--dur-fast) var(--ease),
      transform var(--dur) var(--ease-out);
  }
  .page-icon :global(.page-glyph) {
    width: 1em;
    height: 1em;
    stroke-width: 1.4;
    vertical-align: 0;
  }
  .page-icon :global(.page-glyph.notion-glyph),
  .page-icon :global(img.page-glyph) {
    width: 78px;
    height: 78px;
    vertical-align: 0;
  }
  .page-icon:hover {
    background: var(--fill);
  }
  .page-icon:active {
    transform: scale(0.96);
  }
  .tool {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: var(--h-sm);
    padding: 0 10px 0 8px;
    border-radius: var(--r-sm);
    font-size: var(--fs-ui);
    font-weight: var(--fw-500);
    color: var(--text-3);
    transition:
      background-color var(--dur-fast) var(--ease),
      color var(--dur-fast) var(--ease);
  }
  .tool:hover {
    background: var(--fill);
    color: var(--text-2);
  }
  .title {
    margin: 0 0 10px;
    font-family: var(--font-page);
    font-size: var(--title-fs);
    font-weight: var(--fw-700);
    line-height: 1.15;
    letter-spacing: -0.03em;
    color: var(--text);
    overflow-wrap: break-word;
    text-wrap: balance;
    outline: none;
    cursor: text;
  }
  :global(:root[data-font="serif"]) .title {
    letter-spacing: -0.015em;
  }
  :global(:root[data-font="mono"]) .title {
    font-size: calc(var(--title-fs) * 0.85);
    letter-spacing: -0.02em;
  }
  .title:empty::before {
    content: attr(data-placeholder);
    color: var(--text-4);
  }
  .tail {
    min-height: 35vh;
    cursor: text;
  }
  .starters {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin-top: 18px;
    font-family: var(--font-ui);
    animation: starters-in var(--dur) var(--ease) both;
  }
  @keyframes starters-in {
    from {
      opacity: 0;
    }
  }
  .starters-label {
    margin-right: 4px;
    font-size: var(--fs-footnote);
    color: var(--text-3);
  }
  .starter {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 10px;
    border-radius: var(--r-sm);
    box-shadow: inset 0 0 0 1px var(--hairline);
    font-size: var(--fs-ui);
    color: var(--text-2);
    transition:
      background-color var(--dur-fast) var(--ease),
      color var(--dur-fast) var(--ease);
  }
  .starter:hover {
    background: var(--fill);
    color: var(--text);
  }
  .starter :global(.icon) {
    color: var(--text-3);
  }
  .starter-icon {
    font-size: 13px;
  }
  .page-side-panel {
    width: 280px;
    flex: none;
    position: sticky;
    top: 16px;
    margin: 24px 20px 24px 0;
    padding: 14px;
    border-radius: var(--r-md);
    border: 1px solid var(--hairline);
    background: var(--bg-2);
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .side-panel-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12px;
    font-weight: var(--fw-600);
    color: var(--text-2);
  }
  .side-close {
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: var(--r-xs);
    color: var(--text-3);
  }
  .side-close:hover {
    background: var(--fill);
    color: var(--text);
  }
  .side-prop-row {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .side-prop-name {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 2px 4px;
    border-radius: var(--r-xs);
    font-size: 12px;
    color: var(--text-3);
    text-align: left;
  }
  .side-prop-name:hover {
    background: var(--fill);
    color: var(--text);
  }
  .side-prop-val {
    display: flex;
    align-items: center;
    min-height: 26px;
    padding: 2px 6px;
    border-radius: var(--r-xs);
    font-size: var(--fs-ui);
    text-align: left;
  }
  .side-prop-val:hover {
    background: var(--fill);
  }
  .empty-val {
    color: var(--text-3);
    font-size: 12px;
  }
</style>
