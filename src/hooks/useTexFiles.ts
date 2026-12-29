// useTexFiles.ts — asks once to download the TeX files, and removes them.

import { useEffect, useState } from 'react';
import { confirm } from '../lib/dialogs.tauri';
import { errorText } from '../lib/errorText';
import type { TexInstall, TexRemoval } from '../lib/generated/api';
import { request } from '../lib/service.tauri';
import { amount, texInstall } from '../lib/texFiles';
import { tell } from '../lib/tell';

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
    let removable: TexRemoval;
    try {
      removable = await request('texRemovable', {});
    } catch (e) {
      tell(`The TeX files cannot be removed: ${errorText(e)}`);
      return;
    }
    const removes = await confirm({
      title: 'Remove TeX Files',
      message: `This deletes Maleficium's TeX files, ${amount(removable.bytes)} in ${removable.folder}. The next compile has to download them again.`,
      okLabel: 'Remove',
    });
    if (!removes) return;
    // The log says how it went. One that failed may have taken the folder away.
    await request('texRemove', {}).catch(() => {});
    setAsked(await texInstall());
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
