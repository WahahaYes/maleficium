import { useEffect } from 'react';
import { reportFile } from '../lib/viewReport';

const SETTLED_MS = 500;

/** Tells the session which file of the project shows, once it has settled. */
export function useViewReport(projectId: string | null, rel: string | null) {
  useEffect(() => {
    if (!projectId || !rel) return;
    const t = setTimeout(() => reportFile(projectId, rel), SETTLED_MS);
    return () => clearTimeout(t);
  }, [projectId, rel]);
}
