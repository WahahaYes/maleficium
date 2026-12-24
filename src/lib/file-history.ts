// file-history.ts — file-op undo (separate from text undo).
//
// 50-entry memory stack of paths and trash tokens only, never file bytes.

export interface FileHistoryEntry {
  /** Original absolute path before the op. */
  originalPath: string;
  /** What the service takes to restore the file from its trash. */
  token: string;
  at: number;
}

const MAX_ENTRIES = 50;

export class FileHistory {
  private stack: FileHistoryEntry[] = [];

  get size(): number {
    return this.stack.length;
  }

  record(e: Omit<FileHistoryEntry, 'at'> & { at?: number }): void {
    this.stack.push({ ...e, at: e.at ?? Date.now() });
    if (this.stack.length > MAX_ENTRIES) {
      this.stack.splice(0, this.stack.length - MAX_ENTRIES);
    }
  }

  pop(): FileHistoryEntry | undefined {
    return this.stack.pop();
  }

  list(): FileHistoryEntry[] {
    return [...this.stack];
  }

  clear(): void {
    this.stack.length = 0;
  }
}
