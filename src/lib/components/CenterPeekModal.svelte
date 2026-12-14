<script lang="ts">
  /** Centered peek dialog for opening database pages inline ("Center peek"). */
  import Icon from './Icon.svelte';
  import PageView from './PageView.svelte';
  import DatabaseView from '../db/DatabaseView.svelte';
  import { api } from '../api';
  import { store } from '../store.svelte';
  import { split } from '../split.svelte';
  import { ui } from '../ui.svelte';
  import type { Page } from '../types';

  const id = $derived(ui.centerPeek);
  const page = $derived(id ? store.byId.get(id) : undefined);
  let fullPage = $state<Page | null>(null);
  $effect(() => {
    const pid = id;
    const meta = page;
    fullPage = null;
    if (!pid || !meta || meta.kind === 'database') return;
    let cancelled = false;
    void api.getPage(pid).then((p) => { if (!cancelled) fullPage = p; }).catch(() => {});
    return () => { cancelled = true; };
  });

  function close() {
    ui.centerPeek = null;
  }

  function openFull() {
    const pid = id;
    if (!pid) return;
    close();
    store.open(pid);
  }

  function openSide() {
    const pid = id;
    if (!pid) return;
    close();
    split.show(pid);
  }
</script>

{#if id && page}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="peek-backdrop"
    role="dialog"
    aria-modal="true"
    aria-label={page.title || 'Page preview'}
    tabindex="-1"
    onclick={(e) => e.target === e.currentTarget && close()}
    onkeydown={(e) => e.key === 'Escape' && close()}
  >
    <div class="peek-modal">
      <div class="peek-bar">
        <div class="peek-left">
          <button type="button" class="peek-btn" onclick={openFull} data-tip="Open as full page">
            <Icon name="expand" size={14} />
            <span>Open as page</span>
          </button>
          <button type="button" class="peek-btn" onclick={openSide} data-tip="Open in side peek">
            <Icon name="split" size={14} />
          </button>
        </div>
        <div class="peek-right">
          <button type="button" class="peek-btn" onclick={close} aria-label="Close">
            <Icon name="x" size={15} />
          </button>
        </div>
      </div>
      <div class="peek-body">
        {#key id}
          {#if page.kind === 'database'}
            <DatabaseView {id} />
          {:else if fullPage}
            <PageView page={fullPage} />
          {:else}
            <div style="padding:36px;color:var(--text-3);font-size:var(--fs-ui);">Loading…</div>
          {/if}
        {/key}
      </div>
    </div>
  </div>
{/if}

<style>
  .peek-backdrop {
    position: fixed;
    inset: 0;
    z-index: 480;
    display: grid;
    place-items: center;
    padding: 24px;
    background: rgba(0, 0, 0, 0.45);
    backdrop-filter: blur(2px);
  }
  .peek-modal {
    display: flex;
    flex-direction: column;
    width: min(940px, 92vw);
    height: min(86vh, 920px);
    border-radius: var(--r-lg, 12px);
    background: var(--bg);
    box-shadow:
      0 0 0 1px var(--hairline),
      0 20px 60px rgba(0, 0, 0, 0.35);
    overflow: hidden;
  }
  .peek-bar {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 40px;
    padding: 0 12px;
    border-bottom: 1px solid var(--hairline);
    background: var(--bg);
  }
  .peek-left,
  .peek-right {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .peek-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 26px;
    padding: 0 8px;
    border-radius: var(--r-xs);
    font-size: var(--fs-ui);
    color: var(--text-2);
  }
  .peek-btn:hover {
    background: var(--fill);
    color: var(--text);
  }
  .peek-body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding-bottom: 40px;
    scrollbar-width: thin;
  }
</style>
