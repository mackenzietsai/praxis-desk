<script lang="ts">
  import PageIcon from './PageIcon.svelte';
  import { onMount, tick } from 'svelte';
  import Icon from './Icon.svelte';
  import Editor from '../editor/Editor.svelte';
  import TagRow from '../ui/TagRow.svelte';
  import RowProperties from '../db/RowProperties.svelte';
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

  function pickCover(e: MouseEvent) {
    ui.pickFile(
      e.currentTarget as Element,
      (files) => {
        const img = files.find((f) => f.mime.startsWith('image/')) ?? files[0];
        if (img) {
          const url = fileUrl(img.stored);
          void store.update(page.id, { cover: url }, { immediate: true });
          if (databases.rows[page.id]) void databases.setCover(page.id, url);
        }
      },
      { multiple: false },
    );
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

<article class="page" class:full={meta?.fullWidth}>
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
    <div class="head-tools" class:always-show={empty || backlinkPages.length > 0}>
      {#if backlinkPages.length > 0}
        <div class="backlinks-wrap">
          <button class="tool backlink-btn" onclick={() => (showBacklinks = !showBacklinks)}>
            <Icon name="backlink" size={14} />
            {backlinkPages.length} {backlinkPages.length === 1 ? 'backlink' : 'backlinks'}
          </button>
          {#if showBacklinks}
            <div class="backlinks-pop popover">
              <div class="bl-head">Linked to this page</div>
              {#each backlinkPages as bp (bp.id)}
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
    <RowProperties rowId={page.id} />
  {/if}

  <!-- Sync's documents becoming ready (or going away) builds the editor again -->
  {#key syncState.generation}
    <Editor bind:this={editor} {page} {onstats} onempty={(e) => (empty = e)} />
  {/key}

  {#if empty}
    <div class="starters" aria-label={t('pages.starters.region')}>
      <span class="starters-label">{t('pages.starters.startWith')}</span>
      {#each STARTERS as s (s.key)}
        <button class="starter" onclick={() => useStarter(s)} data-tip={s.hint}><span class="starter-icon"><PageIcon icon={s.icon} /></span>{s.label}</button>
      {/each}
      <button class="starter" onclick={startDatabase} data-tip={t('pages.starters.databaseHint')}><Icon name="database" size={14} />{t('pages.starters.database')}</button>
    </div>
  {/if}

  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="tail" onclick={onTailClick}></div>
</article>

<style>
  .page {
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
    margin-top: -40px;
    background: var(--bg);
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
    width: 80px;
    height: 80px;
    margin: 0 0 10px -8px;
    font-size: 60px;
    line-height: 1;
    border-radius: var(--r-lg);
    transition:
      background-color var(--dur-fast) var(--ease),
      transform var(--dur) var(--ease-out);
  }
  /* A line icon this big reads best a little smaller and finer than an emoji. */
  .page-icon :global(.page-glyph) {
    width: 0.86em;
    height: 0.86em;
    stroke-width: 1.4;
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
</style>
