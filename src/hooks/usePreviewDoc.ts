import { previewOf, type PreviewDoc, type PreviewSource } from '../lib/preview-bus';
import { useSession } from './useSession';

/** The pdf of `source`, as its last compile or clean left it. */
export function usePreviewDoc(source: PreviewSource | null): PreviewDoc | null {
  const outputs = useSession((s) => (source ? s.get(source.rootId)?.outputs : undefined));
  return previewOf(outputs, source);
}
