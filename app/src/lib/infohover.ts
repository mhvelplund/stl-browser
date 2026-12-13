// Which folder's info box is open. A tile or result row asks for it with the `infoHover` action; one
// `InfoBox` (mounted once) shows it. The box opens after the pointer has rested on the item and
// closes on leave, press, scroll, blur or drag, so it can't stay behind (an OLE drag-out swallows
// the pointer events, so `pointerleave` alone isn't enough).
import type { View } from "./api";
import { REST_MS, movedAway } from "./info";

/** The folder to describe: `name` as listed at `path`, and its real paths for the box's first section. */
export type HoverTarget = { view: View; path: string[]; name: string; real: string[]; showHidden: boolean };

/** What the page tells its tiles and rows (as Svelte context): the view, whether Show hidden is on,
 * and the folder the listing shows (a search hit says its own `parent`). */
export const INFO_CONTEXT = "folder-info";
export type InfoContext = { view: () => View; showHidden: () => boolean; listPath: () => string[] };

/** What the box shows now, and where the pointer rested. */
export type Shown = { target: HoverTarget; x: number; y: number } | null;

let current: Shown = null;
const listeners = new Set<(s: Shown) => void>();
let timer: ReturnType<typeof setTimeout> | undefined;

function set(s: Shown) {
  current = s;
  for (const cb of listeners) cb(s);
}

/** Follow what is shown (called at once with the current state); returns the unsubscribe. */
export function watchInfo(cb: (s: Shown) => void): () => void {
  listeners.add(cb);
  cb(current);
  return () => listeners.delete(cb);
}

/** Cancel a wait and close the box. */
export function closeInfo() {
  clearTimeout(timer);
  timer = undefined;
  if (current) set(null);
}

let wired = false;
function wire() {
  if (wired || typeof window === "undefined") return;
  wired = true;
  const opts = { capture: true, passive: true };
  for (const e of ["pointerdown", "pointercancel", "scroll", "wheel", "keydown", "contextmenu", "dragstart"]) {
    window.addEventListener(e, closeInfo, opts);
  }
  window.addEventListener("blur", closeInfo);
}

/** Open the box for the element's target once the pointer rests on it. `target` is read when the
 * wait ends (so it sees current props) and may return null for items that keep a plain tooltip. */
export function infoHover(node: HTMLElement, target: () => HoverTarget | null) {
  wire();
  let origin: { x: number; y: number } | null = null;

  function wait(x: number, y: number) {
    clearTimeout(timer);
    origin = { x, y };
    timer = setTimeout(() => {
      timer = undefined;
      const t = target();
      if (t && origin) set({ target: t, x: origin.x, y: origin.y });
    }, REST_MS);
  }

  const enter = (e: PointerEvent) => {
    if (e.buttons === 0) wait(e.clientX, e.clientY);
  };
  const move = (e: PointerEvent) => {
    // a held button is a press or a drag; the tag dots have a popover of their own
    if (e.buttons !== 0 || (e.target as Element | null)?.closest?.(".dots")) {
      closeInfo();
      origin = null;
      return;
    }
    if (current) return;
    if (!origin || movedAway(origin, e.clientX, e.clientY)) wait(e.clientX, e.clientY);
  };
  const leave = () => {
    closeInfo();
    origin = null;
  };

  node.addEventListener("pointerenter", enter);
  node.addEventListener("pointermove", move);
  node.addEventListener("pointerleave", leave);
  return {
    destroy() {
      node.removeEventListener("pointerenter", enter);
      node.removeEventListener("pointermove", move);
      node.removeEventListener("pointerleave", leave);
      if (origin) leave(); // the item vanished (a listing changed) under a waiting or open box
    },
  };
}
