<script lang="ts">
  import { scopeLabel } from "./search";

  let {
    asList = $bindable(),
    scope,
    note,
    onClose,
  }: {
    /** Show the results as a compact list instead of tiles. */
    asList: boolean;
    scope: string[];
    note: string;
    onClose: () => void;
  } = $props();
</script>

<div class="bar">
  <span class="label">Duplicate archives</span>
  <span class="scope" title={scope.join("/")}>{scopeLabel(scope)}</span>
  {#if note}<span class="note">{note}</span>{/if}
  <span class="grow"></span>
  <button
    type="button"
    class="btn"
    aria-label={asList ? "Show results as tiles" : "Show results as a list"}
    title={asList ? "Show results as tiles" : "Show results as a list"}
    onclick={() => (asList = !asList)}
  >
    {#if asList}
      <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.6">
        <rect x="2" y="2" width="5" height="5" rx="1" /><rect x="9" y="2" width="5" height="5" rx="1" /><rect x="2" y="9" width="5" height="5" rx="1" /><rect x="9" y="9" width="5" height="5" rx="1" />
      </svg>
    {:else}
      <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round">
        <path d="M2.5 4h11M2.5 8h11M2.5 12h11" />
      </svg>
    {/if}
  </button>
  <button type="button" class="btn" aria-label="Close duplicates" title="Close (Esc)" onclick={onClose}>
    <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" /></svg>
  </button>
</div>

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 20px;
    background: var(--bar);
    border-bottom: 1px solid var(--line);
  }
  .label {
    font-size: 13px;
    font-weight: 600;
    color: var(--text-strong);
  }
  .grow {
    flex: 1 1 auto;
  }
  .scope,
  .note {
    color: var(--muted);
    font-size: 13px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 40ch;
  }
  .btn {
    width: 34px;
    height: 34px;
    padding: 0;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--ctl-line);
    border-radius: 8px;
    background: var(--ctl);
    color: var(--muted);
    cursor: pointer;
  }
  .btn:hover {
    background: var(--ctl-hover);
    color: var(--text-strong);
  }
</style>
