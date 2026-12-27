import { describe, expect, it } from 'vitest';
import { mainFileTip } from './mainFileTip';
import { fileIn } from './projectFile';

const file = fileIn('p1', 'a.tex');

describe('mainFileTip', () => {
  it('names the source of the pick', () => {
    expect(mainFileTip(null, 'scan')).toBe('No main file detected');
    expect(mainFileTip(file, 'config')).toBe('Main file (your choice): a.tex');
    expect(mainFileTip(file, 'magic')).toContain('%!TEX root');
    expect(mainFileTip(file, 'scan')).toContain('auto-detected');
    expect(mainFileTip(file, 'single')).toContain('only .tex file');
    expect(mainFileTip(file, 'none')).toBe('Main file: a.tex');
  });
});
