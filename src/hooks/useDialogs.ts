import { useCallback, useState } from 'react';
import type { AppDialog } from '../lib/actionGroups';

// What the menus open: one modal at a time, the file finder / command
// palette (by prefix: `>` lists commands), and the template gallery.
export function useDialogs() {
  const [current, show] = useState<AppDialog | null>(null);
  const [palettePrefix, palette] = useState<string | null>(null);
  const [templateOpen, template] = useState(false);
  const close = useCallback(() => show(null), []);
  return { current, show, close, palettePrefix, palette, templateOpen, template };
}

export type Dialogs = ReturnType<typeof useDialogs>;
