// templates.ts — project templates over the operation contract, and the
// gallery's groups.

import { request } from './core-request.tauri';
import type { Created, TemplateInfo, TemplateList } from './generated/api';

export type { Created, TemplateInfo, TemplateList };

export async function listTemplates(): Promise<TemplateList> {
  return await request('templateList', {});
}

export async function instantiateTemplate(
  template: string,
  parent: string,
  name: string,
): Promise<Created> {
  return await request('templateCreate', { template, parent, name });
}

export async function welcomeProject(): Promise<Created> {
  return await request('templateCreate', { template: 'welcome', parent: null, name: null });
}

/** One category of the gallery and its templates. */
export type GalleryGroup = { category: string; items: TemplateInfo[] };

/** The gallery: templates grouped by category in first-seen order, each group sorted by name. */
export function galleryGroups(list: TemplateInfo[]): GalleryGroup[] {
  const by = new Map<string, TemplateInfo[]>();
  for (const t of list) {
    const items = by.get(t.category);
    if (items) items.push(t);
    else by.set(t.category, [t]);
  }
  return [...by].map(([category, items]) => ({
    category,
    items: [...items].sort((a, b) => a.name.localeCompare(b.name)),
  }));
}
