<script lang="ts">
  import PageIcon from '../components/PageIcon.svelte';
  import Icon from '../components/Icon.svelte';
  import type { MenuEntry, SuggestionState } from './suggestion.svelte';

  let { ctl }: { ctl: SuggestionState } = $props();

  let el = $state<HTMLDivElement>();
  let height = $state(0);

  // Place below the caret, or above it when there isn't room.
  const pos = $derived.by(() => {
    const r = ctl.rect;
    if (!r) return { left: -9999, top: -9999 };
    const width = 320;
    const left = Math.max(8, Math.min(r.left, window.innerWidth - width - 8));
    const below = r.bottom + 8;
    const top = below + height > window.innerHeight - 8 && r.top - height - 8 > 8 ? r.top - height - 8 : below;
    return { left, top };
  });

  // Keep the selected row in view while navigating with the keyboard.
  $effect(() => {
    const i = ctl.selected;
    el?.querySelector(`[data-index="${i}"]`)?.scrollIntoView({ block: 'nearest' });
  });

  function groupStart(items: MenuEntry[], i: number) {
    return items[i].group && items[i].group !== items[i - 1]?.group ? items[i].groupLabel : null;
  }
</script>

<div
  class="suggest popover"
  bind:this={el}
  bind:clientHeight={height}
  style:left="{pos.left}px"
  style:top="{pos.top}px"
  role="listbox"
>
  {#if ctl.items.length === 0}
    <div class="empty">{ctl.empty}</div>
    {:else}
      <div class="list-scroll">
        {#each ctl.items as item, i (item.id)}
          {@const header = groupStart(ctl.items, i)}
          {#if header}<div class="group">{header}</div>{/if}
          <button
            class="row"
            class:selected={i === ctl.selected}
            data-index={i}
            role="option"
            aria-selected={i === ctl.selected}
            onmousedown={(e) => e.preventDefault()}
            onmousemove={() => (ctl.selected = i)}
            onclick={() => ctl.pick(i)}
          >
            <span class="glyph">
              {#if item.emoji}<span class="emoji"><PageIcon icon={item.emoji} /></span>{:else if item.label}<span class="label">{item.label}</span>{:else if item.icon}<Icon name={item.icon} size={16} />{/if}
            </span>
            <span class="text">
              <span class="title">{item.title}</span>
            </span>
            {#if item.hint}<kbd>{item.hint}</kbd>{/if}
          </button>
        {/each}
      </div>
      <div class="suggest-foot">
        <span>Close menu</span>
        <kbd>esc</kbd>
      </div>
    {/if}
</div>

<style>
  .suggest {
    position: fixed;
    z-index: 60;
    width: 288px;
    display: flex;
    flex-direction: column;
    max-height: min(400px, 56vh);
    overflow: hidden;
    padding: 0;
    animation: suggest-in var(--dur) var(--ease-out);
  }
  .list-scroll {
    flex: 1;
    overflow-y: auto;
    padding: 4px;
    scrollbar-width: none;
  }
  .list-scroll::-webkit-scrollbar {
    display: none;
  }
  .suggest-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 7px 12px;
    border-top: 1px solid var(--hairline);
    font-size: var(--fs-ui);
    color: var(--text-3);
  }
  @keyframes suggest-in {
    from {
      opacity: 0;
      transform: translateY(-3px) scale(0.98);
    }
  }
  .group {
    background: none;
    border-radius: 0;
    padding: 8px 10px 4px;
    font-size: 11px;
    font-weight: var(--fw-600);
    letter-spacing: 0.01em;
    color: var(--text-3);
  }
  .group:first-child {
    padding-top: 4px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 32px;
    padding: 4px 10px 4px 8px;
    border-radius: 5px;
    text-align: left;
  }
  .row.selected {
    background: var(--fill-2);
  }
  .glyph {
    flex: none;
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    color: var(--text-2);
  }
  .emoji {
    font-size: 18px;
    line-height: 1;
  }
  .label {
    font-size: 13px;
    font-weight: var(--fw-650);
    letter-spacing: -0.01em;
  }
  .text {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
    flex: 1;
  }
  .title {
    font-size: var(--fs-body-ui);
    font-weight: var(--fw-500);
    color: var(--text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  kbd {
    flex: none;
    font-family: var(--font-mono);
    font-size: 11px;
  }
  .empty {
    padding: 12px 12px;
    font-size: var(--fs-ui);
    color: var(--text-3);
  }
</style>
