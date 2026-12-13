// The update dialog's text: its headline, the release-note headings and the download progress.
import type { UpdateInfo, UpdateProgress } from "./api.ts";

/** How long after startup the app looks for a newer release, so the check never competes with the first listing. */
export const UPDATE_CHECK_DELAY = 3000;

export const headline = (u: Pick<UpdateInfo, "latest" | "current">) => `Version ${u.latest} is available (you have ${u.current})`;

const TITLES: Record<string, string> = { feat: "New", fix: "Fixed", "breaking change": "Breaking changes" };

/** A commitizen heading (`Feat`, `Fix`, `BREAKING CHANGE`) in plain words; others as they are. */
export function sectionTitle(title: string): string {
  return TITLES[title.trim().toLowerCase()] ?? (title.trim() || "Changes");
}

const mb = (bytes: number) => (bytes / (1024 * 1024)).toFixed(1);

/** The busy line while Update now downloads the installer. */
export function progressText(p: UpdateProgress | null): string {
  if (!p || p.received === 0) return "Downloading…";
  return p.total ? `Downloading… ${mb(p.received)} of ${mb(p.total)} MB` : `Downloading… ${mb(p.received)} MB`;
}
