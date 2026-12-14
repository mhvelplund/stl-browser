// The answers of `folder_info`, kept per folder until an index run or a tag / hide edit may have
// changed them. An answer that was still on its way when that happened is returned but not kept.
import type { FolderInfo } from "./api";

/** The cache key: listing path, name and Show hidden (a name may contain `/`, so segments are joined unambiguously). */
export const infoKey = (path: string[], name: string, showHidden: boolean): string => JSON.stringify([path, name, showHidden]);

type Fetch = (path: string[], name: string, showHidden: boolean) => Promise<FolderInfo>;

export function createInfoCache(fetch: Fetch) {
  const done = new Map<string, FolderInfo>();
  const pending = new Map<string, Promise<FolderInfo>>();
  let generation = 0;
  return {
    get(path: string[], name: string, showHidden: boolean): Promise<FolderInfo> {
      const key = infoKey(path, name, showHidden);
      const hit = done.get(key);
      if (hit) return Promise.resolve(hit);
      const flying = pending.get(key);
      if (flying) return flying;
      const started = generation;
      const p = fetch(path, name, showHidden)
        .then((info) => {
          if (started === generation) done.set(key, info);
          return info;
        })
        .finally(() => {
          if (pending.get(key) === p) pending.delete(key);
        });
      pending.set(key, p);
      return p;
    },
    /** Forget everything: an index run or a tag / hide edit may have changed the answers. */
    invalidate() {
      generation++;
      done.clear();
      pending.clear();
    },
  };
}
