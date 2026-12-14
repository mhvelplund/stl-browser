<script lang="ts">
  // The one confirmation of a delete: what goes (up to 10 names with their real paths), the total
  // size, the archives that will be rewritten and merged folders. Cancel has the focus; Escape is
  // Cancel and Enter on Delete deletes.
  import { onMount } from "svelte";
  import type { DeletePlan } from "./api.ts";
  import { archivesLine, binNote, heading, mergedNote, rows, summary } from "./delete.ts";

  let { plan, onCancel, onDelete }: { plan: DeletePlan; onCancel: () => void; onDelete: () => void } = $props();

  let dialog: HTMLDialogElement | undefined = $state();
  let cancelButton: HTMLButtonElement | undefined = $state();
  const list = $derived(rows(plan));

  onMount(() => {
    dialog?.showModal();
    cancelButton?.focus();
    return () => dialog?.close();
  });

  function cancel(e: Event) {
    e.preventDefault();
    onCancel();
  }
</script>

<dialog bind:this={dialog} aria-labelledby="delete-title" oncancel={cancel} onkeydown={(e) => e.stopPropagation()}>
  <h1 id="delete-title">{heading(plan)}</h1>
  <p class="muted">{summary(plan)}</p>
  <ul class="items">
    {#each list.rows as item, i (i)}
      <li>
        <span class="name">{item.name}</span>
        {#each item.real as r, j (j)}
          <span class="real">{r}</span>
        {/each}
      </li>
    {/each}
  </ul>
  {#if list.more}
    <p class="muted">{list.more}</p>
  {/if}
  {#each plan.merged as m (m.name)}
    <p class="warn">{mergedNote(m)}</p>
  {/each}
  {#if plan.archives.length}
    <div class="warn">
      <p>{archivesLine(plan)}</p>
      <ul>
        {#each plan.archives as a (a)}
          <li class="real">{a}</li>
        {/each}
      </ul>
    </div>
  {/if}
  <p class="muted">{binNote(plan)}</p>
  <div class="buttons">
    <button type="button" bind:this={cancelButton} onclick={onCancel}>Cancel</button>
    <button type="button" class="danger" onclick={onDelete}>Delete</button>
  </div>
</dialog>

<style>
  dialog {
    width: min(600px, calc(100vw - 48px));
    max-height: calc(100vh - 96px);
    padding: 20px 24px;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--bar);
    color: var(--text);
    box-shadow: 0 12px 40px rgba(0, 0, 0, 0.4);
    font-size: 13px;
    flex-direction: column;
    gap: 10px;
  }
  dialog[open] {
    display: flex;
  }
  dialog::backdrop {
    background: rgba(0, 0, 0, 0.45);
  }
  h1 {
    margin: 0;
    font-size: 17px;
    font-weight: 600;
    color: var(--text-strong);
    overflow-wrap: anywhere;
  }
  p {
    margin: 0;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .items {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .items li {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .name {
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .real {
    color: var(--muted);
    font-family: "IBM Plex Mono", "Cascadia Mono", monospace;
    font-size: 12px;
    overflow-wrap: anywhere;
  }
  .muted {
    color: var(--muted);
  }
  .warn {
    color: var(--warn);
  }
  .warn ul {
    margin-top: 2px;
    padding-left: 12px;
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 4px;
  }
  button {
    height: 32px;
    padding: 0 14px;
    border-radius: 6px;
    border: 1px solid var(--ctl-line);
    background: var(--ctl);
    color: var(--text);
    font-size: 13px;
    cursor: pointer;
  }
  button:hover {
    background: var(--ctl-hover);
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  button.danger {
    border-color: var(--error);
    color: var(--error);
    font-weight: 500;
  }
</style>
