<script lang="ts">
  import type { HideState, Tag } from "./api";
  import TagPill from "./TagPill.svelte";
  import { dotKinds, dotLabel, groupByKind, KIND_LABEL } from "./tags";

  let {
    tags,
    inherited = [],
    hiding = null,
    inline = false,
  }: {
    /** The item's own tags: their kinds get solid dots. */
    tags: Tag[];
    /** Tags from folders above: a kind only they have gets a dotted dot. */
    inherited?: Tag[];
    /** Hidden items get a dot of their own: solid when hidden itself, dotted when a folder above hides it. */
    hiding?: HideState;
    /** In a row, not over a tile's art. */
    inline?: boolean;
  } = $props();

  const dots = $derived(dotKinds(tags, inherited, hiding));
  const groups = $derived(groupByKind(tags));
  const inheritedGroups = $derived(groupByKind(inherited));
  const label = $derived(dotLabel(tags, inherited, hiding));

  const GAP = 8;
  let host = $state<HTMLElement | null>(null);
  let pop = $state<HTMLElement | null>(null);
  let open = $state(false);
  let pos = $state({ left: 0, top: 0 });

  function show() {
    open = true;
  }

  function hide() {
    open = false;
  }

  // `pointerleave` may never come (an OLE drag-out swallows the pointer events): a press, a
  // cancelled pointer, a scroll or the window losing focus close the popover too.
  $effect(() => {
    if (!open) return;
    const opts = { capture: true, passive: true };
    const events = ["pointerdown", "pointercancel", "scroll"] as const;
    for (const e of events) window.addEventListener(e, hide, opts);
    window.addEventListener("blur", hide);
    return () => {
      for (const e of events) window.removeEventListener(e, hide, opts);
      window.removeEventListener("blur", hide);
    };
  });

  // Place the popover under the dots, right-aligned, and keep it inside the window.
  $effect(() => {
    if (!open || !host || !pop) return;
    const r = host.getBoundingClientRect();
    const w = pop.offsetWidth;
    const h = pop.offsetHeight;
    let left = r.right - w;
    let top = r.bottom + 6;
    if (top + h > window.innerHeight - GAP) top = r.top - 6 - h;
    left = Math.max(GAP, Math.min(left, window.innerWidth - w - GAP));
    top = Math.max(GAP, Math.min(top, window.innerHeight - h - GAP));
    pos = { left, top };
  });
</script>

{#if dots.length}
  <span
    class="dots"
    class:inline
    role="img"
    aria-label={label}
    title=""
    bind:this={host}
    onpointerenter={show}
    onpointerleave={hide}
  >
    {#each dots as d (d.kind)}<span class="dot {d.kind}" class:inherited={d.inherited}></span>{/each}
  </span>
  {#if open}
    <!-- an empty title stops the tile's path tooltip from showing over the popover -->
    <span class="pop" role="presentation" title="" bind:this={pop} style:left="{pos.left}px" style:top="{pos.top}px">
      {#each groups as [kind, ts] (kind)}
        <span class="group">
          <span class="label">{KIND_LABEL[kind]}</span>
          <span class="pills">{#each ts as t (t.name)}<TagPill tag={t} />{/each}</span>
        </span>
      {/each}
      {#each inheritedGroups as [kind, ts] (kind)}
        <span class="group">
          <span class="label">{KIND_LABEL[kind]} · from above</span>
          <span class="pills">{#each ts as t (t.name)}<TagPill tag={t} inherited />{/each}</span>
        </span>
      {/each}
      {#if hiding}
        <span class="group">
          <span class="label">{KIND_LABEL.hidden}{hiding === "inherited" ? " · from above" : ""}</span>
        </span>
      {/if}
    </span>
  {/if}
{/if}

<style>
  .dots {
    position: absolute;
    right: 8px;
    bottom: 8px;
    display: flex;
    gap: 3px;
    padding: 3px;
    border-radius: 8px;
    background: var(--chip);
  }
  .dots.inline {
    position: static;
    flex: none;
    background: transparent;
  }
  .dot {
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
  /* inherited only: a dotted ring in the kind's colour round a faint fill, the same 8px */
  .dot.inherited {
    box-sizing: border-box;
    border: 1px dotted currentColor;
    box-shadow: none;
    background: transparent;
  }
  .dot.inherited.user {
    color: var(--tag-user);
    background: color-mix(in srgb, var(--tag-user) 30%, transparent);
  }
  .dot.inherited.support {
    color: var(--tag-support);
    background: color-mix(in srgb, var(--tag-support) 30%, transparent);
  }
  .dot.inherited.creator {
    color: var(--tag-creator);
    background: color-mix(in srgb, var(--tag-creator) 30%, transparent);
  }
  .dot.inherited.hidden {
    color: var(--tag-hidden);
    background: color-mix(in srgb, var(--tag-hidden) 30%, transparent);
  }
  .dot.inherited.edition {
    color: var(--tag-edition);
    background: color-mix(in srgb, var(--tag-edition) 30%, transparent);
  }
  .pop {
    position: fixed;
    z-index: 50;
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-width: 260px;
    box-sizing: border-box;
    padding: 8px 10px;
    border: 1px solid var(--ctl-line);
    border-radius: 8px;
    background: var(--bar);
    color: var(--text);
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.35);
    pointer-events: none;
  }
  .group {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .label {
    font: 500 10px var(--mono);
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .pills {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
</style>
