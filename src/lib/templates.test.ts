import { describe, expect, it } from 'vitest';
import { galleryGroups, type TemplateInfo } from './templates';

const t = (id: string, name: string, category: string): TemplateInfo => ({
  id,
  name,
  description: '',
  category,
  main: 'main.tex',
});

describe('galleryGroups', () => {
  it('groups templates by category in first-seen order, each sorted by name', () => {
    const groups = galleryGroups([
      t('article', 'Article', 'Papers'),
      t('report', 'Report', 'Long documents'),
      t('journal', 'Journal Paper', 'Papers'),
      t('book', 'Book', 'Long documents'),
    ]);
    expect(groups.map((g) => g.category)).toEqual(['Papers', 'Long documents']);
    expect(groups[0].items.map((i) => i.id)).toEqual(['article', 'journal']);
    expect(groups[1].items.map((i) => i.id)).toEqual(['book', 'report']);
    expect(galleryGroups([])).toEqual([]);
  });
});
