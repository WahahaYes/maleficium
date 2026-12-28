import { Annotation, type Transaction } from '@codemirror/state';

/**
 * Marks a transaction that loads text the app already holds (a reload, a
 * restored revision, a replace). The editor must not report it back as an
 * edit: the echo would mark the buffer dirty, then autosave and recompile.
 */
export const externalSync = Annotation.define<boolean>();

/** Whether any of these transactions is an edit the user (or a command) made. */
export function hasUserEdit(transactions: readonly Transaction[]): boolean {
  return transactions.some((tr) => tr.docChanged && !tr.annotation(externalSync));
}
