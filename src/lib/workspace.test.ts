import { describe, expect, it, vi } from 'vitest';
import { MAX_BUFFERS } from './buffers';
import { activeBuffer, activeText, createWorkspace, relInProject } from './workspace';

const A = '/p/a.tex';
const B = '/p/b.tex';

describe('workspace', () => {
  it('starts with no document open, and edits go nowhere', () => {
    const ws = createWorkspace();
    expect(ws.get().active).toBeNull();
    expect(ws.get().buffers.size).toBe(0);
    expect(activeText(ws.get())).toBe('');
    const before = ws.get();
    ws.edit('typed');
    expect(ws.get()).toBe(before);
  });

  it('closing the last document leaves none open', () => {
    const ws = createWorkspace();
    ws.openBuffer(A, 'a');
    ws.drop(A);
    expect(ws.get().active).toBeNull();
    expect(ws.get().buffers.size).toBe(0);
    expect(activeBuffer(ws.get())).toBeUndefined();
    // A preview has no buffer: closing it leaves none open too.
    ws.activate('/p/fig.png', 'preview');
    ws.drop('/p/fig.png');
    expect(ws.get().active).toBeNull();
  });

  it('opening a path twice keeps its buffer and unsaved edits', () => {
    const ws = createWorkspace();
    ws.openBuffer(A, 'a');
    ws.edit('a edited');
    ws.openBuffer(B, 'b');
    ws.openBuffer(A, 'from disk again');
    expect(activeText(ws.get())).toBe('a edited');
    expect(ws.get().buffers.get(A)?.dirty).toBe(true);
  });

  it('closing the showing file shows the most recently opened of the rest', () => {
    const ws = createWorkspace();
    ws.openBuffer(A, 'a');
    ws.openBuffer(B, 'b');
    ws.openBuffer('/p/c.tex', 'c');
    ws.drop('/p/c.tex');
    expect(ws.get().active?.path).toBe(B);
    // Closing a file that is not showing leaves the view alone.
    ws.drop(A);
    expect(ws.get().active?.path).toBe(B);
    expect([...ws.get().buffers.keys()]).toEqual([B]);
  });

  it('the buffer cap never evicts the file being opened or an unsaved one', () => {
    const ws = createWorkspace();
    ws.openBuffer('/p/dirty.tex', 'd');
    ws.edit('unsaved');
    for (let i = 0; i < MAX_BUFFERS + 3; i++) ws.openBuffer(`/p/${i}.tex`, String(i));
    const open = [...ws.get().buffers.keys()];
    expect(open.length).toBe(MAX_BUFFERS);
    expect(open).toContain('/p/dirty.tex');
    expect(open).toContain(`/p/${MAX_BUFFERS + 2}.tex`);
    expect(ws.get().active?.path).toBe(`/p/${MAX_BUFFERS + 2}.tex`);
  });

  it('an edit applies to the showing text only', () => {
    const ws = createWorkspace();
    ws.openBuffer(A, 'a');
    ws.activate('/p/big.tex', 'large');
    const before = ws.get();
    ws.edit('ignored');
    expect(ws.get()).toBe(before);
    ws.activate(A);
    ws.edit('a2');
    expect(ws.get().buffers.get(A)).toMatchObject({ value: 'a2', dirty: true, disk: 'a' });
    // A save of what was there before the last edit leaves that edit unsaved.
    ws.markSaved(A, 'a1');
    expect(ws.get().buffers.get(A)).toMatchObject({ value: 'a2', dirty: true, disk: 'a1' });
    ws.markSaved(A, 'a2');
    expect(ws.get().buffers.get(A)).toMatchObject({ value: 'a2', dirty: false, disk: 'a2' });
  });

  it('tells listeners about changes and not about echoes', () => {
    const ws = createWorkspace();
    ws.openBuffer(A, 'a');
    const heard = vi.fn();
    const stop = ws.subscribe(heard);
    ws.edit('a');
    ws.setStatus(ws.get().status);
    ws.activate(A);
    ws.markSaved(A, 'a');
    expect(heard).not.toHaveBeenCalled();
    ws.edit('a2');
    expect(heard).toHaveBeenCalledOnce();
    stop();
    ws.edit('a3');
    expect(heard).toHaveBeenCalledOnce();
  });

  it('a rename moves the buffer and the view together', () => {
    const ws = createWorkspace();
    ws.openBuffer(A, 'a');
    ws.edit('a2');
    ws.openBuffer(B, 'b');
    ws.rename(B, '/p/c.tex');
    expect(ws.get().active).toEqual({ path: '/p/c.tex', kind: 'text' });
    ws.rename(A, '/p/d.tex');
    expect(ws.get().active?.path).toBe('/p/c.tex');
    expect(ws.get().buffers.get('/p/d.tex')).toMatchObject({ value: 'a2', dirty: true });
    // A previewed file has no buffer; its view still follows the rename.
    ws.activate('/p/fig.png', 'preview');
    ws.rename('/p/fig.png', '/p/plot.png');
    expect(ws.get().active).toEqual({ path: '/p/plot.png', kind: 'preview' });
  });

  it('disk content replaces a buffer on reload and is only noted on acknowledge', () => {
    const ws = createWorkspace();
    ws.openBuffer(A, 'a');
    ws.edit('mine');
    ws.acknowledgeDisk(A, 'theirs');
    expect(ws.get().buffers.get(A)).toMatchObject({ value: 'mine', dirty: true, disk: 'theirs' });
    ws.reload(A, 'theirs');
    expect(ws.get().buffers.get(A)).toMatchObject({ value: 'theirs', dirty: false });
    ws.setText(A, 'replaced');
    expect(ws.get().buffers.get(A)).toMatchObject({ value: 'replaced', dirty: true });
  });

  it('names a file relative to the open project', () => {
    const ws = createWorkspace();
    expect(relInProject(ws.get(), A)).toBeNull();
    ws.setProject({ root: '/p', rootId: 'r1', watched: true });
    expect(relInProject(ws.get(), A)).toBe('a.tex');
    expect(relInProject(ws.get(), '/elsewhere/x.tex')).toBeNull();
  });
});
