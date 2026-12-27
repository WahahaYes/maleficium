import { previewOf, type PreviewDoc } from '../lib/preview-bus';
import { partsOf, type ProjectFile } from '../lib/projectFile';
import { useSession } from './useSession';

/** The pdf of `source`, as its last compile or clean left it. */
export function usePreviewDoc(source: ProjectFile | null): PreviewDoc | null {
  const outputs = useSession((s) => (source ? s.get(partsOf(source).rootId)?.outputs : undefined));
  return previewOf(outputs, source);
}
