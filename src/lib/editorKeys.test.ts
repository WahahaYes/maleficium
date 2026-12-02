import { describe, expect, it, vi } from 'vitest';
import { searchKeymap } from '@codemirror/search';
import type { EditorView } from '@codemirror/view';
import { allRows, type Chord } from './commandTable';
import { appOwnedEditorKeys, editorKey } from './editorKeys';

describe('editorKey', () => {
  it('writes the held modifiers and the key in CodeMirror syntax', () => {
    expect(editorKey({ key: 'g', mod: true }, 'g')).toBe('Mod-g');
    expect(editorKey({ key: 'P', mod: true, shift: true }, 'P')).toBe('Shift-Mod-p');
    expect(editorKey({ key: 'j', mod: true, alt: true }, 'j')).toBe('Alt-Mod-j');
    expect(editorKey({ key: 'ArrowRight', shift: true, alt: true }, 'ArrowRight')).toBe(
      'Shift-Alt-ArrowRight',
    );
    expect(editorKey({ key: 'F12' }, 'F12')).toBe('F12');
    expect(editorKey({ key: '-', mod: true }, '-')).toBe('Mod--');
    expect(editorKey({ key: '=', also: ['+'], mod: true }, '+')).toBe('Mod-+');
  });
});

describe('appOwnedEditorKeys', () => {
  const view = {} as EditorView;
  const keys = () => appOwnedEditorKeys(() => {}).map((b) => b.key);

  it('claims every search key that would open the stock panel', () => {
    const owned = new Set(keys());
    const stock = searchKeymap
      .flatMap((b) => [b.key, b.mac, b.win, b.linux])
      .filter((k): k is string => !!k && /^(Mod-f|Mod-g|Shift-Mod-g|F3|Shift-F3)$/.test(k));
    expect(stock.length).toBeGreaterThan(0);
    for (const k of stock) expect(owned, k).toContain(k);
  });

  it('claims the table chords scoped global or editor, in both shift states for shift any', () => {
    const owned = new Set(keys());
    for (const k of [
      'Mod-g',
      'Mod-o',
      'Shift-Mod-p',
      'Shift-Mod-f',
      'Alt-Mod-j',
      'F12',
      'Shift-Alt-ArrowRight',
      'Shift-Alt-ArrowLeft',
      'Mod-=',
      'Shift-Mod-=',
      'Mod-+',
      'Shift-Mod-+',
      'Mod--',
      'Shift-Mod-_',
    ]) {
      expect(owned, k).toContain(k);
    }
  });

  it('leaves keys scoped outside the editor or text to CodeMirror', () => {
    const owned = new Set(keys());
    const outside = allRows()
      .map((r) => r.chord)
      .filter((c): c is Chord => c?.scope === 'outside-editor' || c?.scope === 'outside-text');
    expect(outside.length).toBeGreaterThan(0);
    expect(owned).not.toContain('Mod-a');
    expect(owned).not.toContain('?');
    expect(owned).not.toContain('Shift-?');
  });

  it('lists no key twice', () => {
    const all = keys();
    expect(new Set(all).size).toBe(all.length);
  });

  it('routes find keys to the app bar and swallows the other owned keys', () => {
    const openBar = vi.fn();
    const bindings = new Map(appOwnedEditorKeys(openBar).map((b) => [b.key, b.run!]));
    expect(bindings.get('F3')!(view)).toBe(true);
    expect(bindings.get('Shift-F3')!(view)).toBe(true);
    expect(bindings.get('Mod-f')!(view)).toBe(true);
    expect(openBar).toHaveBeenCalledTimes(3);
    for (const k of ['Mod-g', 'Shift-Mod-g', 'Shift-Alt-ArrowRight', 'Shift-Alt-ArrowLeft']) {
      expect(bindings.get(k)!(view), k).toBe(true);
    }
    expect(openBar).toHaveBeenCalledTimes(3);
  });
});
