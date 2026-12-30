import { useCallback, useState } from 'react';
import type { ProjectFile } from '../lib/projectFile';
import type { AppDialog } from '../lib/actionGroups';

/** The name that is asked for: of a new file in the folder `at`, or a new one of the file `at`. */
interface Naming {
  does: 'create' | 'rename';
  at: ProjectFile;
}

// What the menus open: one modal at a time, the file finder / command
// palette (by prefix: `>` lists commands), and the template gallery.
export function useDialogs() {
  const [current, show] = useState<AppDialog | null>(null);
  const [palettePrefix, palette] = useState<string | null>(null);
  const [templateOpen, template] = useState(false);
  // Kept while the dialog fades.
  const [naming, setNaming] = useState<Naming>();
  const name = (does: Naming['does'], at: ProjectFile) => {
    setNaming({ does, at });
    show('name');
  };
  const close = useCallback(() => show(null), []);
  return { current, show, close, naming, name, palettePrefix, palette, templateOpen, template };
}

export type Dialogs = ReturnType<typeof useDialogs>;
