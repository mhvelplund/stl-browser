<script lang="ts">
  import type { View } from "./api";
  import { MODELS_TIP } from "./dupes";
  import { crumbs, type Nav } from "./nav";

  let {
    nav,
    view,
    busy,
    onBack,
    onUp,
    onCrumb,
    onView,
    onAdd,
    onRescan,
    showHidden,
    onShowHidden,
    searching,
    onSearch,
    dupes,
    dupesOff,
    onDupes,
    tagsOpen,
    onTags,
  }: {
    nav: Nav;
    view: View;
    busy: boolean;
    onBack: () => void;
    onUp: () => void;
    onCrumb: (path: string[]) => void;
    onView: (v: View) => void;
    onAdd: () => void;
    onRescan: () => void;
    /** Hidden items are listed (dimmed) instead of left out. */
    showHidden: boolean;
    onShowHidden: () => void;
    searching: boolean;
    onSearch: () => void;
    /** Duplicate archives are shown. */
    dupes: boolean;
    /** Find duplicates isn't available (the Models view). */
    dupesOff: boolean;
    onDupes: () => void;
    tagsOpen: boolean;
    onTags: () => void;
  } = $props();

  const trail = $derived(crumbs(nav.path));
  const other: View = $derived(view === "models" ? "files" : "models");
  const toggleLabel = $derived(`Switch to ${other === "models" ? "Models" : "Files"}?`);
  let bar: HTMLElement | undefined = $state();

  // keep the current folder in view when the path is longer than the bar
  $effect(() => {
    trail;
    if (bar) bar.scrollLeft = bar.scrollWidth;
  });
</script>

<header>
  <div class="brand">
    <svg width="24" height="24" viewBox="0 0 26 26" aria-hidden="true" fill="none" stroke="var(--accent)" stroke-width="1.8" stroke-linejoin="round">
      <path d="M13 2 23 7.5v11L13 24 3 18.5v-11z" /><path d="M3 7.5 13 13l10-5.5M13 13v11" />
    </svg>
    <span>STL Browser</span>
  </div>
  <div class="group">
    <button type="button" class="btn icon" aria-label="Back" title="Back (Alt+Left)" disabled={!nav.back.length} onclick={onBack}>
      <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path d="M10 3 5 8l5 5" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" /></svg>
    </button>
    <button type="button" class="btn icon" aria-label="Up one folder" title="Up (Backspace, mouse Back)" disabled={!nav.path.length} onclick={onUp}>
      <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path d="M3 10l5-5 5 5" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" /></svg>
    </button>
  </div>
  <nav aria-label="Breadcrumb" class="crumbs" bind:this={bar}>
    {#each trail as c, i (i)}
      {#if i > 0}<span class="sep" aria-hidden="true">›</span>{/if}
      <button type="button" class="crumb" class:last={i === trail.length - 1} aria-current={i === trail.length - 1 ? "page" : undefined} onclick={() => onCrumb(c.path)}>{c.name}</button>
    {/each}
  </nav>
  <div class="group">
    <!-- shows the view it switches to: a box for Models, a page for Files -->
    <button type="button" class="btn icon" aria-label={toggleLabel} title={toggleLabel} onclick={() => onView(other)}>
      {#if other === "models"}
        <svg width="16" height="16" viewBox="0 0 26 26" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linejoin="round">
          <path d="M13 2 23 7.5v11L13 24 3 18.5v-11z" /><path d="M3 7.5 13 13l10-5.5M13 13v11" />
        </svg>
      {:else}
        <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
          <rect x="2.5" y="2" width="11" height="12" rx="1" /><path d="M5 5.5h6M5 8h6M5 10.5h6" />
        </svg>
      {/if}
    </button>
    <!-- an eye while hidden items are shown, a struck-through eye while they are left out -->
    <button
      type="button"
      class="btn icon"
      class:on={showHidden}
      aria-label={showHidden ? "Hide hidden items" : "Show hidden items"}
      aria-pressed={showHidden}
      title={showHidden ? "Hide hidden items" : "Show hidden items"}
      onclick={onShowHidden}
    >
      <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
        <path d="M1.5 8S4 3.5 8 3.5 14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8z" /><circle cx="8" cy="8" r="2" />
        {#if !showHidden}<path d="M2.5 13.5 13.5 2.5" />{/if}
      </svg>
    </button>
    <button type="button" class="btn icon" class:on={searching} aria-label="Search" aria-pressed={searching} title="Search in this folder" onclick={onSearch}>
      <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><circle cx="7" cy="7" r="4.5" fill="none" stroke="currentColor" stroke-width="1.8" /><path d="M10.5 10.5 14 14" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" /></svg>
    </button>
    <!-- two overlapping squares: a thing and its copy -->
    <button
      type="button"
      class="btn icon"
      class:on={dupes}
      disabled={dupesOff}
      aria-label="Find duplicates"
      aria-pressed={dupes}
      title={dupesOff ? MODELS_TIP : "Find duplicate archives in this folder"}
      onclick={onDupes}
    >
      <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round">
        <rect x="2" y="5" width="8.5" height="8.5" rx="1.2" /><path d="M5.5 5V3.2A1.2 1.2 0 0 1 6.7 2h6.1A1.2 1.2 0 0 1 14 3.2v6.1a1.2 1.2 0 0 1-1.2 1.2H10.5" />
      </svg>
    </button>
    <button
      type="button"
      class="btn icon"
      class:on={tagsOpen}
      aria-label={tagsOpen ? "Hide tags" : "Show tags"}
      aria-pressed={tagsOpen}
      title={tagsOpen ? "Hide tags" : "Show tags"}
      onclick={onTags}
    >
      <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round">
        <path d="M2.5 2.5h5.2l6 6-5.2 5.2-6-6z" /><circle cx="5.5" cy="5.5" r="1" fill="currentColor" stroke="none" />
      </svg>
    </button>
    <button
      type="button"
      class="btn icon"
      disabled={busy}
      aria-label={nav.path.length ? "Rescan folder" : "Rescan all"}
      title={nav.path.length ? "Rescan this folder and the folders in it" : "Rescan every indexed folder"}
      onclick={onRescan}
    >
      <span class="glyph" aria-hidden="true">🗘</span>
    </button>
    <button type="button" class="btn primary" disabled={busy} onclick={onAdd}>
      <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" /></svg>
      Add folder
    </button>
  </div>
</header>

<style>
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
    padding: 12px 20px;
    background: var(--bar);
    border-bottom: 1px solid var(--line);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-right: 8px;
    font-weight: 600;
    font-size: 15px;
  }
  .group {
    display: flex;
    gap: 6px;
  }
  .btn {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 36px;
    padding: 0 14px;
    border-radius: 8px;
    border: 1px solid var(--ctl-line);
    background: var(--ctl);
    font-size: 13px;
    font-weight: 500;
    cursor: pointer;
  }
  .btn:hover:not(:disabled) {
    background: var(--ctl-hover);
  }
  .btn:disabled {
    opacity: 0.4;
    cursor: default;
  }
  .btn.icon {
    width: 36px;
    padding: 0;
    justify-content: center;
  }
  .btn.on {
    background: var(--ctl-line);
    color: var(--text-strong);
  }
  .glyph {
    font: 18px/1 "Segoe UI Symbol", sans-serif;
  }
  .btn.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent);
  }
  .btn.primary:hover:not(:disabled) {
    background: var(--accent-hover);
    border-color: var(--accent-hover);
  }
  .crumbs {
    display: flex;
    align-items: center;
    gap: 2px;
    flex: 1 1 320px;
    min-width: 0;
    height: 36px;
    padding: 0 6px;
    box-sizing: border-box;
    border-radius: 8px;
    background: var(--ctl);
    border: 1px solid var(--ctl-line);
    overflow-x: auto;
    scrollbar-width: none;
  }
  .sep {
    color: var(--faint);
    font-size: 12px;
  }
  .crumb {
    flex: none;
    border: 0;
    background: transparent;
    color: var(--muted);
    font-size: 13px;
    padding: 4px 6px;
    border-radius: 6px;
    cursor: pointer;
    white-space: nowrap;
  }
  .crumb:hover {
    background: var(--ctl-hover);
    color: var(--text);
  }
  .crumb.last {
    color: var(--text-strong);
    font-weight: 500;
  }
</style>
