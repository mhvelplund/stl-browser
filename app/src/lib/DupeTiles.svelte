<script lang="ts">
  // Duplicate results as tiles, one section per set under its header. Not virtualized (a result has
  // at most 1000 tiles), so the rubber band and the visible range come from the DOM.
  import type { SvelteMap } from "svelte/reactivity";
  import type { Hit, View } from "./api";
  import type { Rect } from "./band";
  import { bandGesture } from "./bandgesture";
  import { current, type Extras } from "./carousel";
  import type { Mods } from "./selection";
  import { hitId, whereShort } from "./search";
  import Tile from "./Tile.svelte";

  let {
    hits,
    headers,
    view,
    scope,
    selected,
    onSelect,
    onBand,
    onClear,
    onOpen,
    onScroll,
    urls,
    extras,
    chosen,
    onSlot,
    onVisible,
    onDragOut,
    onMenu,
  }: {
    /** Every set's hits in order. */
    hits: Hit[];
    /** The header of each set, by the index of its first hit. */
    headers: Map<number, string>;
    view: View;
    scope: string[];
    /** The selected hits' `hitId`. */
    selected: ReadonlySet<string>;
    onSelect: (h: Hit, mods: Mods) => void;
    onBand: (ids: string[], ctrl: boolean, fresh: boolean) => void;
    onClear: () => void;
    onOpen: (h: Hit) => void;
    onScroll: () => void;
    urls: SvelteMap<number, string | null>;
    extras: Extras;
    chosen: SvelteMap<string, number>;
    onSlot: (h: Hit, slot: number) => void;
    /** The hit index range on screen, `[first, last)`. */
    onVisible: (r: { first: number; last: number }) => void;
    onDragOut: (h: Hit) => void;
    onMenu: (h: Hit, x: number, y: number) => void;
  } = $props();

  /** The hits of each set, with the index of the first one. */
  const sections = $derived.by(() => {
    const out: { head: string; at: number; hits: Hit[] }[] = [];
    for (const [at, head] of headers) {
      const next = [...headers.keys()].filter((k) => k > at).sort((a, b) => a - b)[0] ?? hits.length;
      out.push({ head, at, hits: hits.slice(at, next) });
    }
    return out.sort((a, b) => a.at - b.at);
  });

  let el: HTMLDivElement | undefined = $state();
  let box = $state<Rect | null>(null);

  const band = bandGesture(() => el, {
    startsOn: (t) => !t.closest(".tile"),
    hits: (r) => {
      const out: string[] = [];
      for (const c of el?.querySelectorAll<HTMLElement>("[data-i]") ?? []) {
        const [x0, y0, x1, y1] = [c.offsetLeft, c.offsetTop, c.offsetLeft + c.offsetWidth, c.offsetTop + c.offsetHeight];
        if (x1 > r.x0 && x0 < r.x1 && y1 > r.y0 && y0 < r.y1) out.push(hitId(hits[Number(c.dataset.i)]));
      }
      return out;
    },
    onBand: (ids, ctrl, fresh) => onBand(ids, ctrl, fresh),
    onClear: () => onClear(),
    onRect: (r) => (box = r),
  });

  // report the range of tiles on screen, for the thumbnail requests
  $effect(() => {
    hits;
    if (!el) return;
    const on = new Set<number>();
    const io = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          const i = Number((e.target as HTMLElement).dataset.i);
          if (e.isIntersecting) on.add(i);
          else on.delete(i);
        }
        const all = [...on];
        onVisible(all.length ? { first: Math.min(...all), last: Math.max(...all) + 1 } : { first: 0, last: 0 });
      },
      { root: el, rootMargin: "200px 0px" },
    );
    for (const c of el.querySelectorAll("[data-i]")) io.observe(c);
    return () => io.disconnect();
  });
</script>

<!-- the rubber band is a mouse extra; keyboard users have Ctrl+A and the tiles' own buttons -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="scroller"
  bind:this={el}
  onscroll={() => {
    onScroll();
    band.scrolled();
  }}
  onpointerdown={band.down}
  onpointermove={band.move}
  onpointerup={band.up}
  onpointercancel={band.cancel}
>
  {#each sections as s (s.at)}
    <h2 class="head">{s.head}</h2>
    <div class="tiles">
      {#each s.hits as h, k (hitId(h))}
        <div class="cell" data-i={s.at + k}>
          <Tile
            item={h}
            {view}
            selected={selected.has(hitId(h))}
            slot={current(h, chosen, extras)}
            caption={whereShort(h.parent, scope)}
            {urls}
            {extras}
            onSelect={(i, m) => onSelect(i as Hit, m)}
            onOpen={(i) => onOpen(i as Hit)}
            onSlot={(i, sl) => onSlot(i as Hit, sl)}
            onDragOut={(i) => onDragOut(i as Hit)}
            onMenu={(i, x, y) => onMenu(i as Hit, x, y)}
          />
        </div>
      {/each}
    </div>
  {/each}
  {#if box}
    <div class="band" style:left="{box.x0}px" style:top="{box.y0}px" style:width="{box.x1 - box.x0}px" style:height="{box.y1 - box.y0}px"></div>
  {/if}
</div>

<style>
  .scroller {
    position: relative;
    user-select: none; /* a rubber band would select the names */
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
    padding: 4px 20px 20px;
  }
  .head {
    margin: 16px 0 8px;
    font-size: 13px;
    font-weight: 600;
    color: var(--muted);
  }
  .tiles {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
    gap: 8px;
  }
  .cell {
    min-width: 0;
  }
  .band {
    position: absolute;
    z-index: 2;
    pointer-events: none;
    border: 1px solid var(--sel-line);
    background: color-mix(in srgb, var(--sel-line) 18%, transparent);
  }
</style>
