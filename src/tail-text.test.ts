import {expect,it} from 'vitest';
import {fittingTail} from './tail-text';

it('limits layout work for long live previews and preserves the last words',()=>{
 const text='Example text. '.repeat(20000)+'Final words.';
 let longest=0;
 const result=fittingTail(text,value=>{
  longest=Math.max(longest,value.length);
  return value.length<=180;
 });
 expect(longest).toBeLessThanOrEqual(512);
 expect(result).toMatch(/^\u2026 .*Final words\.$/);
 expect(result.length).toBeLessThanOrEqual(180);
});

it('expands for large cards and never cuts an emoji or accent in half',()=>{
 const text='x'.repeat(1200);
 expect(fittingTail(text,v=>v.length<=1200)).toBe(text);
 expect(fittingTail(text,v=>v.length<=700)).toBe('\u2026 '+'x'.repeat(698));
 for(const glyph of ['e\u0301','\u{1F469}\u{1F3FD}\u200D\u{1F4BB}']){
  const value='z'.repeat(900)+glyph+'abc';
  expect(fittingTail(value,v=>v.length<=6)).toBe('\u2026 abc');
  expect(fittingTail(value,v=>v.length<=5+glyph.length)).toBe('\u2026 '+glyph+'abc');
 }
});
