<script lang="ts">
  // The folder info box: real paths, then `N files · X MB`, then the tags found on its files.
  // Mounted once; `infohover.ts` says what to show and where. Never takes the pointer.
  import { onMount } from "svelte";
  import { infoCache, type FolderInfo } from "./api";
  import { moreLabel, place, rowLabel, summary, tagRows } from "./info";
  import { watchInfo, type Shown } from "./infohover";

  let shown = $state<Shown>(null);
  let info = $state<FolderInfo | null>(null);
  let pop = $state<HTMLElement | null>(null);
  let pos = $state<{ left: number; top: number } | null>(null);
  /** Counts asks, so an answer for a box that was closed or replaced is dropped. */
  let ask = 0;

  onMount(() => watchInfo((s) => (shown = s)));

  $effect(() => {
    const s = shown;
    const mine = ++ask;
    info = null;
    pos = null;
    if (!s) return;
    const { view, path, name, showHidden } = s.target;
    infoCache
      .get(view, path, name, showHidden)
      .then((i) => {
        if (mine === ask) info = i;
      })
      .catch(() => {
        // a folder that vanished: the paths stay, nothing else is claimed
      });
  });

  // Place the box once it is rendered (and again when the answer changes its size); hidden until then.
  $effect(() => {
    if (!shown || !pop) return;
    info;
    pos = place({ x: shown.x, y: shown.y }, { width: pop.offsetWidth, height: pop.offsetHeight }, { width: window.innerWidth, height: window.innerHeight });
  });

  const rows = $derived(info ? tagRows(info.tags) : { rows: [], more: 0 });
</script>

{#if shown}
  <div
    class="info"
    role="tooltip"
    bind:this={pop}
    style:left="{pos?.left ?? 0}px"
    style:top="{pos?.top ?? 0}px"
    style:visibility={pos ? "visible" : "hidden"}
  >
    <div class="paths">{#each shown.target.real as r (r)}<span>{r}</span>{/each}</div>
    <div class="line"></div>
    <div class="summary">{info ? summary(info) : "…"}</div>
    {#if rows.rows.length}
      <div class="line"></div>
      <ul class="tags">
        {#each rows.rows as t (t.kind + ":" + t.name)}
          <li><span class="dot {t.kind}"></span><span class="tag">{rowLabel(t)}</span><span class="n">× {t.count}</span></li>
        {/each}
      </ul>
      {#if rows.more > 0}<div class="more">{moreLabel(rows.more)}</div>{/if}
    {/if}
  </div>
{/if}

<style>
  .info {
    position: fixed;
    z-index: 60;
    box-sizing: border-box;
    min-width: 200px;
    max-width: min(520px, calc(100vw - 16px));
    padding: 8px 10px;
    border: 1px solid var(--ctl-line);
    border-radius: 8px;
    background: var(--bar);
    color: var(--text);
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.35);
    font-size: 12px;
    pointer-events: none;
  }
  .paths {
    display: flex;
    flex-direction: column;
    gap: 2px;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .line {
    height: 1px;
    margin: 7px 0;
    background: var(--line);
  }
  .summary {
    font-weight: 500;
  }
  .tags {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 3px 16px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .tags li {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .tag {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .n {
    flex: none;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .more {
    margin-top: 4px;
    color: var(--muted);
  }
  .dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.35);
  }
  .dot.user {
    background: var(--tag-user);
  }
  .dot.support {
    background: var(--tag-support);
  }
  .dot.creator {
    background: var(--tag-creator);
  }
  .dot.edition {
    background: var(--tag-edition);
  }
  .dot.hidden {
    background: var(--tag-hidden);
  }
</style>
