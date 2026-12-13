<script lang="ts">
  import { onMount } from 'svelte';
  import { databases } from '../databases.svelte';
  import { store } from '../store.svelte';
  import Icon from './Icon.svelte';

  let { open = $bindable(false) }: { open: boolean } = $props();

  function apiUrl(path: string): string {
    if (typeof window !== 'undefined') {
      const m = window.location.pathname.match(/^(\/harness\/[^/]+)/);
      if (m) return `${m[1]}${path}`;
    }
    return path;
  }

  interface ExtCal {
    provider: 'icloud' | 'google';
    id: string;
    title: string;
    source: string;
    writable: boolean;
  }

  interface CalTarget {
    provider: string;
    calendarId: string;
    calendarName: string;
  }

  let loading = $state(false);
  let syncing = $state(false);
  let statusMsg = $state('');
  let icloudOk = $state(false);
  let icloudErr = $state<string | null>(null);
  let icloudCals = $state<ExtCal[]>([]);
  let googleConnected = $state(false);
  let googleHasCfg = $state(false);
  let googleErr = $state<string | null>(null);
  let googleCals = $state<ExtCal[]>([]);
  let linkedCount = $state(0);

  let enabled = $state(false);
  let tasksDbId = $state('');
  let projectsDbId = $state('');
  let relPropId = $state('');
  let datePropId = $state('');
  let fallbackKey = $state('');
  let projectMap = $state<Record<string, string>>({});

  let gClientId = $state('');
  let gClientSecret = $state('');
  let showGoogleForm = $state(false);

  const allCals = $derived([...icloudCals, ...googleCals]);
  const dbList = $derived(Object.values(databases.schemas));
  const selectedTasksSchema = $derived(tasksDbId ? databases.schemas[tasksDbId] : undefined);
  const projectRows = $derived(
    projectsDbId ? store.pages.filter((p) => p.parentId === projectsDbId && !p.deletedAt) : []
  );

  function targetToKey(t?: CalTarget | null): string {
    if (!t || !t.calendarId) return '';
    return `${t.provider}::${t.calendarId}`;
  }

  function keyToTarget(key: string): CalTarget | null {
    if (!key) return null;
    const idx = key.indexOf('::');
    if (idx < 0) return null;
    const provider = key.slice(0, idx);
    const calendarId = key.slice(idx + 2);
    const found = allCals.find((c) => c.provider === provider && c.id === calendarId);
    return { provider, calendarId, calendarName: found?.title ?? calendarId };
  }

  async function refreshStatus() {
    loading = true;
    try {
      const res = await fetch(apiUrl('/api/calendar/status'));
      const d = await res.json();
      icloudOk = Boolean(d.icloud?.available);
      icloudErr = d.icloud?.error ?? null;
      icloudCals = d.icloud?.calendars ?? [];
      googleConnected = Boolean(d.google?.connected);
      googleHasCfg = Boolean(d.google?.hasClientConfig);
      googleErr = d.google?.error ?? null;
      googleCals = d.google?.calendars ?? [];
      linkedCount = d.linkedCount ?? 0;

      const b = d.bindings ?? {};
      enabled = Boolean(b.enabled);
      tasksDbId = b.tasksDbId ?? '';
      projectsDbId = b.projectsDbId ?? '';
      relPropId = b.projectRelationPropId ?? '';
      datePropId = b.datePropId ?? '';
      fallbackKey = targetToKey(b.fallbackCalendar);
      const nextMap: Record<string, string> = {};
      for (const [pid, tgt] of Object.entries(b.projectCalendars ?? {})) {
        nextMap[pid] = targetToKey(tgt as CalTarget);
      }
      projectMap = nextMap;
    } catch (e: any) {
      statusMsg = e?.message || String(e);
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    if (open) void refreshStatus();
  });

  $effect(() => {
    if (open) void refreshStatus();
  });

  async function saveBindings() {
    const projectCalendars: Record<string, CalTarget> = {};
    for (const [pid, key] of Object.entries(projectMap)) {
      const t = keyToTarget(key);
      if (t) projectCalendars[pid] = t;
    }
    const res = await fetch(apiUrl('/api/calendar/bindings'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        enabled,
        tasksDbId: tasksDbId || null,
        projectsDbId: projectsDbId || null,
        projectRelationPropId: relPropId || null,
        datePropId: datePropId || null,
        fallbackCalendar: keyToTarget(fallbackKey),
        projectCalendars,
      }),
    });
    if (res.ok) statusMsg = 'Bindings saved.';
    else statusMsg = 'Failed to save bindings.';
  }

  async function syncNow() {
    syncing = true;
    statusMsg = 'Syncing...';
    try {
      await saveBindings();
      const res = await fetch(apiUrl('/api/calendar/sync-now'), { method: 'POST' });
      const rep = await res.json();
      statusMsg = `Pulled +${rep.pulledCreated} / ~${rep.pulledUpdated}, Pushed ${rep.pushedUpserted}${rep.errors?.length ? ` (${rep.errors[0]})` : ''}`;
      await Promise.all([store.refresh(), databases.load()]);
      await refreshStatus();
    } catch (e: any) {
      statusMsg = e?.message || String(e);
    } finally {
      syncing = false;
    }
  }

  async function connectGoogle() {
    if (gClientId && gClientSecret) {
      await fetch(apiUrl('/api/calendar/google/config'), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          clientId: gClientId.trim(),
          clientSecret: gClientSecret.trim(),
          redirectUri: `${window.location.origin}/api/calendar/google/callback`,
        }),
      });
    }
    const r = await fetch(
      apiUrl(`/api/calendar/google/auth-url?redirect_uri=${encodeURIComponent(`${window.location.origin}/api/calendar/google/callback`)}`)
    );
    const d = await r.json();
    if (d.url) window.open(d.url, '_blank', 'noopener');
    else statusMsg = d.error || 'Enter Google Client ID & Secret first.';
  }
  function portal(node: HTMLElement) {
    document.body.appendChild(node);
    return {
      destroy() {
        node.remove();
      },
    };
  }
</script>

{#if open}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="cal-sync-backdrop"
    use:portal
    role="presentation"
    onclick={() => (open = false)}
    onkeydown={(e) => e.key === 'Escape' && (open = false)}
  >
    <div
      class="cal-sync-modal"
      role="dialog"
      aria-modal="true"
      aria-label="Calendar Two-Way Sync"
      tabindex="-1"
      onclick={(e) => e.stopPropagation()}
      onkeydown={(e) => e.stopPropagation()}
    >
      <header class="cs-head">
        <div>
          <h3>Calendar Two-Way Sync</h3>
          <p class="cs-sub">Private <code>.md</code> notes &amp; properties stay local. Only Title &amp; Time sync. <span class="cs-pill-muted">{linkedCount} linked</span></p>
        </div>
        <button class="icon-btn cs-close" onclick={() => (open = false)} aria-label="Close">
          <Icon name="x" />
        </button>
      </header>

      <div class="cs-card">
        <div class="cs-card-title">Connected Accounts</div>
        <div class="cs-account-row">
          <div class="cs-account-info">
            <span class="cs-account-name">iCloud / Apple Calendar</span>
            <span class="cs-account-sub">Native EventKit · includes synced Google &amp; iCloud calendars</span>
          </div>
          {#if icloudOk}
            <span class="cs-badge-ok">Connected · {icloudCals.length}</span>
          {:else}
            <span class="cs-badge-warn">{icloudErr || 'Needs macOS Calendar access'}</span>
          {/if}
        </div>
        <div class="cs-divider"></div>
        <div class="cs-account-row">
          <div class="cs-account-info">
            <span class="cs-account-name">Google Calendar (Direct API)</span>
            <span class="cs-account-sub">{googleConnected ? `${googleCals.length} calendars synced` : googleHasCfg ? 'OAuth app ready' : 'Optional if already synced via Apple Calendar'}</span>
          </div>
          <div class="cs-actions">
            {#if googleConnected}
              <span class="cs-badge-ok">Connected</span>
            {/if}
            <button class="cs-btn-ghost" onclick={() => (showGoogleForm = !showGoogleForm)}>
              {showGoogleForm ? 'Hide' : googleHasCfg ? 'Sign in with Google' : 'Set up OAuth'}
            </button>
          </div>
        </div>
        {#if showGoogleForm}
          <div class="cs-google-box">
            <input type="text" placeholder="Google OAuth Client ID" bind:value={gClientId} />
            <input type="password" placeholder="Google OAuth Client Secret" bind:value={gClientSecret} />
            <div class="cs-google-actions">
              <button class="cs-btn-primary" onclick={connectGoogle}>Save &amp; Authorize Google</button>
            </div>
          </div>
        {/if}
      </div>

      <div class="cs-card">
        <div class="cs-card-title">Project-Routed Database Bindings</div>
        <div class="cs-grid">
          <label class="cs-field">
            <span class="cs-label">Tasks Database</span>
            <div class="cs-select-wrap">
              <select bind:value={tasksDbId}>
                <option value="">Select database…</option>
                {#each dbList as db}
                  <option value={db.id}>{store.byId.get(db.id)?.title || db.id}</option>
                {/each}
              </select>
              <span class="cs-chevron"><Icon name="chevron-down" size={14} /></span>
            </div>
          </label>
          <label class="cs-field">
            <span class="cs-label">Date Property</span>
            <div class="cs-select-wrap">
              <select bind:value={datePropId}>
                <option value="">Select date field…</option>
                {#each selectedTasksSchema?.properties ?? [] as p}
                  {#if p.type === 'date'}
                    <option value={p.id}>{p.name}</option>
                  {/if}
                {/each}
              </select>
              <span class="cs-chevron"><Icon name="chevron-down" size={14} /></span>
            </div>
          </label>
          <label class="cs-field">
            <span class="cs-label">Projects Database <span class="cs-opt">Optional</span></span>
            <div class="cs-select-wrap">
              <select bind:value={projectsDbId}>
                <option value="">None</option>
                {#each dbList as db}
                  <option value={db.id}>{store.byId.get(db.id)?.title || db.id}</option>
                {/each}
              </select>
              <span class="cs-chevron"><Icon name="chevron-down" size={14} /></span>
            </div>
          </label>
          <label class="cs-field">
            <span class="cs-label">Project Relation <span class="cs-opt">Optional</span></span>
            <div class="cs-select-wrap">
              <select bind:value={relPropId}>
                <option value="">None</option>
                {#each selectedTasksSchema?.properties ?? [] as p}
                  {#if p.type === 'relation'}
                    <option value={p.id}>{p.name}</option>
                  {/if}
                {/each}
              </select>
              <span class="cs-chevron"><Icon name="chevron-down" size={14} /></span>
            </div>
          </label>
          <label class="cs-field cs-full">
            <span class="cs-label">Fallback Calendar <span class="cs-opt">Tasks without a Project</span></span>
            <div class="cs-select-wrap">
              <select bind:value={fallbackKey}>
                <option value="">No fallback calendar</option>
                {#each allCals as c}
                  <option value={`${c.provider}::${c.id}`}>[{c.source}] {c.title}</option>
                {/each}
              </select>
              <span class="cs-chevron"><Icon name="chevron-down" size={14} /></span>
            </div>
          </label>
        </div>

        {#if projectRows.length > 0}
          <div class="cs-projects">
            <div class="cs-card-subtitle">Project → Calendar Routing</div>
            {#each projectRows as pr}
              <div class="cs-project-row">
                <span class="cs-project-name">{pr.title || 'Untitled Project'}</span>
                <div class="cs-select-wrap cs-project-select">
                  <select bind:value={projectMap[pr.id]}>
                    <option value="">Use fallback</option>
                    {#each allCals as c}
                      <option value={`${c.provider}::${c.id}`}>[{c.source}] {c.title}</option>
                    {/each}
                  </select>
                  <span class="cs-chevron"><Icon name="chevron-down" size={14} /></span>
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </div>

      <footer class="cs-foot">
        <label class="cs-switch-row">
          <input class="cs-switch-input" type="checkbox" bind:checked={enabled} />
          <span class="cs-switch-track"><span class="cs-switch-thumb"></span></span>
          <span>Auto-sync every 30s</span>
        </label>
        <div class="cs-actions">
          {#if statusMsg}<span class="cs-muted">{statusMsg}</span>{/if}
          <button class="cs-btn-ghost" onclick={saveBindings} disabled={loading}>Save</button>
          <button class="cs-btn-primary" onclick={syncNow} disabled={syncing}>
            {syncing ? 'Syncing…' : 'Sync Now'}
          </button>
        </div>
      </footer>
    </div>
  </div>
{/if}

<style>
  .cal-sync-backdrop {
    position: fixed;
    inset: 0;
    z-index: 500;
    background: var(--scrim, rgba(0, 0, 0, 0.56));
    backdrop-filter: blur(4px);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 16px;
  }
  .cal-sync-modal {
    width: min(620px, 100%);
    max-height: 86vh;
    overflow-y: auto;
    background: var(--bg-elevated, #1e1e1e);
    border: 1px solid var(--separator, rgba(255, 255, 255, 0.08));
    border-radius: var(--r-xl, 16px);
    box-shadow: var(--shadow-modal, 0 24px 60px rgba(0, 0, 0, 0.55));
    padding: 20px 22px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    color: var(--text, #e8e8e8);
    font-size: 13px;
    outline: none;
  }
  .cs-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 12px;
  }
  .cs-head h3 {
    margin: 0;
    font-size: 16px;
    font-weight: 600;
    letter-spacing: -0.015em;
  }
  .cs-sub {
    margin: 4px 0 0;
    color: var(--text-muted, rgba(255, 255, 255, 0.56));
    font-size: 12px;
    line-height: 1.45;
  }
  .cs-sub code {
    font-size: 11px;
    padding: 1px 5px;
    border-radius: 4px;
    background: rgba(255, 255, 255, 0.07);
  }
  .cs-pill-muted {
    display: inline-block;
    margin-left: 4px;
    padding: 1px 7px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.07);
    font-size: 11px;
  }
  .cs-close {
    flex: none;
    color: var(--text-muted, rgba(255, 255, 255, 0.6));
  }
  .cs-card {
    background: rgba(255, 255, 255, 0.025);
    border: 1px solid var(--separator, rgba(255, 255, 255, 0.08));
    border-radius: 12px;
    padding: 14px 16px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .cs-card-title {
    font-size: 11px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--text-muted, rgba(255, 255, 255, 0.5));
  }
  .cs-card-subtitle {
    font-size: 11.5px;
    font-weight: 500;
    color: var(--text-muted, rgba(255, 255, 255, 0.6));
    margin-bottom: 2px;
  }
  .cs-divider {
    height: 1px;
    background: var(--separator, rgba(255, 255, 255, 0.07));
  }
  .cs-account-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
  }
  .cs-account-info {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .cs-account-name {
    font-size: 13px;
    font-weight: 500;
  }
  .cs-account-sub {
    font-size: 11.5px;
    color: var(--text-muted, rgba(255, 255, 255, 0.5));
  }
  .cs-badge-ok {
    flex: none;
    padding: 3px 9px;
    border-radius: 999px;
    font-size: 11.5px;
    font-weight: 500;
    color: #4ade80;
    background: rgba(74, 222, 128, 0.12);
    border: 1px solid rgba(74, 222, 128, 0.22);
  }
  .cs-badge-warn {
    padding: 3px 9px;
    border-radius: 999px;
    font-size: 11.5px;
    color: #fbbf24;
    background: rgba(251, 191, 36, 0.12);
    border: 1px solid rgba(251, 191, 36, 0.22);
  }
  .cs-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }
  .cs-field {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .cs-full {
    grid-column: 1 / -1;
  }
  .cs-label {
    font-size: 12px;
    font-weight: 500;
    color: var(--text-muted, rgba(255, 255, 255, 0.72));
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .cs-opt {
    font-size: 11px;
    font-weight: 400;
    opacity: 0.6;
  }
  .cs-select-wrap {
    position: relative;
    display: flex;
    align-items: center;
  }
  .cs-select-wrap select {
    width: 100%;
    appearance: none;
    -webkit-appearance: none;
    background: rgba(255, 255, 255, 0.045);
    color: var(--text, #e8e8e8);
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: 8px;
    padding: 8px 32px 8px 11px;
    font-size: 12.5px;
    line-height: 1.3;
    cursor: pointer;
    transition: border-color 140ms ease, background-color 140ms ease;
    outline: none;
  }
  .cs-select-wrap select:hover {
    background: rgba(255, 255, 255, 0.07);
    border-color: rgba(255, 255, 255, 0.18);
  }
  .cs-select-wrap select:focus {
    border-color: rgba(255, 255, 255, 0.32);
    background: rgba(255, 255, 255, 0.08);
  }
  .cs-chevron {
    position: absolute;
    right: 10px;
    pointer-events: none;
    display: flex;
    align-items: center;
    color: var(--text-muted, rgba(255, 255, 255, 0.5));
  }
  .cs-google-box {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 12px;
    border-radius: 9px;
    background: rgba(0, 0, 0, 0.2);
    border: 1px solid var(--separator, rgba(255, 255, 255, 0.07));
  }
  .cs-google-box input {
    background: rgba(255, 255, 255, 0.045);
    color: inherit;
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: 7px;
    padding: 7px 10px;
    font-size: 12.5px;
    outline: none;
  }
  .cs-google-box input:focus {
    border-color: rgba(255, 255, 255, 0.3);
  }
  .cs-google-actions {
    display: flex;
    justify-content: flex-end;
  }
  .cs-projects {
    margin-top: 4px;
    padding-top: 10px;
    border-top: 1px solid var(--separator, rgba(255, 255, 255, 0.07));
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .cs-project-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
  }
  .cs-project-name {
    font-size: 12.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .cs-project-select {
    width: 240px;
    flex: none;
  }
  .cs-foot {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    padding-top: 2px;
  }
  .cs-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .cs-switch-row {
    display: flex;
    align-items: center;
    gap: 9px;
    font-size: 12.5px;
    cursor: pointer;
    user-select: none;
  }
  .cs-switch-input {
    position: absolute;
    opacity: 0;
    width: 0;
    height: 0;
  }
  .cs-switch-track {
    width: 34px;
    height: 19px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.14);
    padding: 2px;
    transition: background-color 160ms ease;
    display: inline-flex;
    align-items: center;
  }
  .cs-switch-thumb {
    width: 15px;
    height: 15px;
    border-radius: 50%;
    background: #fff;
    transition: transform 160ms ease;
  }
  .cs-switch-input:checked + .cs-switch-track {
    background: #34c759;
  }
  .cs-switch-input:checked + .cs-switch-track .cs-switch-thumb {
    transform: translateX(15px);
  }
  .cs-btn-ghost {
    padding: 6px 12px;
    border-radius: 8px;
    font-size: 12.5px;
    font-weight: 500;
    color: var(--text, #e8e8e8);
    background: rgba(255, 255, 255, 0.06);
    border: 1px solid rgba(255, 255, 255, 0.1);
    cursor: pointer;
    transition: background-color 140ms ease;
  }
  .cs-btn-ghost:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.11);
  }
  .cs-btn-primary {
    padding: 6px 14px;
    border-radius: 8px;
    font-size: 12.5px;
    font-weight: 600;
    color: #111;
    background: #f2f2f2;
    border: 1px solid transparent;
    cursor: pointer;
    transition: opacity 140ms ease;
  }
  .cs-btn-primary:hover:not(:disabled) {
    opacity: 0.9;
  }
  .cs-btn-ghost:disabled,
  .cs-btn-primary:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
  .cs-muted {
    color: var(--text-muted, rgba(255, 255, 255, 0.56));
    font-size: 12px;
  }
</style>
