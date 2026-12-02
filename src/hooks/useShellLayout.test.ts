import { describe, expect, it } from 'vitest';
import { clampSideWidth, dragSideWidth, nudgeSideWidth, parseLayout } from './useShellLayout';

describe('parseLayout', () => {
  it('defaults on missing or corrupt prefs', () => {
    const d = { editorRatio: 0.6, logHeight: 160, sideWidth: 260 };
    expect(parseLayout(null)).toEqual(d);
    expect(parseLayout('{nope')).toEqual(d);
  });
  it('clamps stored values and defaults the missing ones', () => {
    expect(parseLayout('{"editorRatio":0.99,"logHeight":5}')).toEqual({
      editorRatio: 0.8,
      logHeight: 80,
      sideWidth: 260,
    });
  });
  it('clamps the side width at both bounds and keeps it in range', () => {
    expect(parseLayout('{"sideWidth":50}').sideWidth).toBe(200);
    expect(parseLayout('{"sideWidth":9000}').sideWidth).toBe(520);
    expect(parseLayout('{"sideWidth":300}').sideWidth).toBe(300);
    expect(clampSideWidth(199)).toBe(200);
    expect(clampSideWidth(521)).toBe(520);
  });
});

describe('side column width', () => {
  it('defaults when the stored layout has no sideWidth', () => {
    const l = parseLayout('{"editorRatio":0.5,"logHeight":100}');
    expect(l.sideWidth).toBe(parseLayout(null).sideWidth);
    expect(l.editorRatio).toBe(0.5);
  });
  it('dragging and nudging change the width within the bounds', () => {
    expect(dragSideWidth(260, 40)).toBe(300);
    expect(dragSideWidth(260, -40)).toBe(220);
    expect(nudgeSideWidth(260, 1)).toBeGreaterThan(260);
    expect(nudgeSideWidth(260, -1)).toBeLessThan(260);
    expect(dragSideWidth(260, -5000)).toBe(200);
    expect(dragSideWidth(260, 5000)).toBe(520);
    expect(nudgeSideWidth(200, -1)).toBe(200);
    expect(nudgeSideWidth(520, 1)).toBe(520);
  });
});
