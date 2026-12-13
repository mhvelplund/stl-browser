<script lang="ts">
  // The modal that offers a newer release: what changed since the running version, newest first,
  // and Not now / Skip this version / Update now. Escape is Not now; while downloading, Not now
  // becomes Cancel, and it and Escape stop the download and close the dialog.
  import { onMount } from "svelte";
  import * as api from "./api.ts";
  import type { UpdateInfo, UpdateProgress } from "./api.ts";
  import { headline, progressText, sectionTitle } from "./update.ts";

  let { info, onClose }: { info: UpdateInfo; onClose: (notice?: string) => void } = $props();

  let dialog: HTMLDialogElement | undefined = $state();
  let busy = $state(false);
  let progress = $state<UpdateProgress | null>(null);
  let error = $state("");

  onMount(() => {
    dialog?.showModal();
    const unlisten = api.onUpdateProgress((p) => (progress = p));
    return () => {
      unlisten.then((f) => f());
      dialog?.close();
    };
  });

  async function skip() {
    try {
      await api.skipUpdate();
      onClose(`Version ${info.latest} skipped`);
    } catch (e) {
      error = `Could not skip this version: ${e}`;
    }
  }

  let cancelled = false;

  async function update() {
    busy = true;
    error = "";
    progress = null;
    try {
      // "launched" quits the app; "page" opened the release page in the browser; "cancelled"
      // follows a close() that already closed the dialog
      if ((await api.installUpdate()) === "page" && !cancelled) onClose(`Opened the release page of version ${info.latest}`);
    } catch (e) {
      if (!cancelled) error = `Could not update: ${e}`;
    } finally {
      busy = false;
    }
  }

  /** Not now, or Cancel while downloading: stop the download (it answers later) and close. */
  function close() {
    if (busy) {
      cancelled = true;
      api.cancelUpdate().catch((e) => console.error("cancel_update failed", e));
    }
    onClose();
  }

  function cancel(e: Event) {
    e.preventDefault();
    close();
  }
</script>

<dialog bind:this={dialog} aria-labelledby="update-title" oncancel={cancel} onkeydown={(e) => e.stopPropagation()}>
  <h1 id="update-title">{headline(info)}</h1>
  <div class="notes">
    {#each info.changes as release (release.version)}
      <section>
        <h2>Version {release.version}</h2>
        {#each release.sections as s, i (i)}
          <h3>{sectionTitle(s.title)}</h3>
          <ul>
            {#each s.items as item, j (j)}
              <li>{#if item.scope}<b>{item.scope}:</b> {/if}{item.text}</li>
            {/each}
          </ul>
        {:else}
          <p class="muted">No release notes</p>
        {/each}
      </section>
    {/each}
  </div>
  {#if error}
    <p class="error">{error}</p>
  {:else if busy}
    <p class="muted">{progressText(progress)}</p>
  {/if}
  <div class="buttons">
    <button type="button" onclick={close}>{busy ? "Cancel" : "Not now"}</button>
    <button type="button" disabled={busy} onclick={skip}>Skip this version</button>
    <button type="button" class="primary" disabled={busy} onclick={update}>Update now</button>
  </div>
</dialog>

<style>
  dialog {
    width: min(560px, calc(100vw - 48px));
    max-height: calc(100vh - 96px);
    padding: 20px 24px;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--bar);
    color: var(--text);
    box-shadow: 0 12px 40px rgba(0, 0, 0, 0.4);
    font-size: 13px;
    flex-direction: column;
    gap: 12px;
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
  }
  .notes {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    padding-right: 4px;
  }
  section + section {
    margin-top: 14px;
    padding-top: 12px;
    border-top: 1px solid var(--line);
  }
  h2 {
    margin: 0 0 6px;
    font-size: 14px;
    font-weight: 600;
  }
  h3 {
    margin: 8px 0 4px;
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  ul {
    margin: 0;
    padding-left: 20px;
  }
  li {
    margin: 2px 0;
    line-height: 1.4;
  }
  b {
    font-weight: 600;
  }
  p {
    margin: 0;
  }
  .muted {
    color: var(--muted);
  }
  .error {
    color: var(--error);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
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
  button:hover:not(:disabled) {
    background: var(--ctl-hover);
  }
  button.primary {
    border-color: var(--accent);
    background: var(--accent);
    color: var(--on-accent);
    font-weight: 500;
  }
  button.primary:hover:not(:disabled) {
    background: var(--accent-hover);
  }
  button:disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
