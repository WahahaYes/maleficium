// useTexFiles.ts — asks once to download the TeX files, and removes them.

import { useEffect, useState } from 'react';
import { errorText } from '../lib/errorText';
import { dialog } from '../lib/fs-provider';
import type { TexInstall } from '../lib/generated/api';
import { request } from '../lib/service.tauri';
import { amount, texInstall } from '../lib/texFiles';
import { workspace } from '../lib/workspace';

export function useTexFiles({
  canCompile,
  compiling,
  compile,
}: {
  /** The project has a main file, whose compile downloads the files. */
  canCompile: boolean;
  /** That compile runs, whoever started it. */
  compiling: boolean;
  compile: () => Promise<void>;
}) {
  /** The download to ask about; null once that is answered. */
  const [asked, setAsked] = useState<TexInstall | null>(null);
  useEffect(() => {
    // A session that cannot be read has said so itself.
    texInstall().then(setAsked, () => {});
  }, []);
  // A compile downloads them unasked.
  if (compiling && asked) setAsked(null);

  async function remove() {
    try {
      const { folder, bytes } = await request('texRemovable', {});
      const removes = await dialog().confirm({
        title: 'Remove TeX Files',
        message: `This deletes Maleficium's TeX files, ${amount(bytes)} in ${folder}. The next compile has to download them again.`,
        okLabel: 'Remove',
      });
      if (!removes) return;
      workspace.setStatus('removing the TeX files…');
      try {
        await request('texRemove', {});
      } finally {
        // One that failed may have taken the folder away first.
        setAsked(await texInstall());
      }
      workspace.setStatus('removed the TeX files');
    } catch (e) {
      workspace.setStatus('the TeX files were not removed');
      // A running compile's progress would take the status line at once.
      await dialog().refuse({ title: 'TeX Files Not Removed', message: errorText(e, 500) });
    }
  }

  return {
    question: canCompile ? asked : null,
    download: () => {
      setAsked(null);
      void compile();
    },
    later: () => setAsked(null),
    remove,
  };
}
