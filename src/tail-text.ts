import type {Action} from 'svelte/action';

// Measure actual wrapped lines, including explicit newlines and the leading ellipsis.
// The saved text remains untouched: card actions copy through the native entry ID.
export const tailText: Action<HTMLDivElement, string> = (node, initial) => {
 let text = initial;
 let destroyed = false;
 const span = document.createElement('span');
 node.append(span);
 function fit() {
  if (destroyed) return;
  const style = getComputedStyle(node);
  const height = node.clientHeight - parseFloat(style.paddingTop) - parseFloat(style.paddingBottom);
  if (node.clientWidth === 0 || height <= 0) return;
  span.textContent = fittingTail(text, value => {
   span.textContent = value;
   return span.offsetHeight <= height;
  });
 }
 const observer = new ResizeObserver(fit);
 observer.observe(node);
 void document.fonts.ready.then(fit);
 document.fonts.addEventListener('loadingdone', fit);
 fit();
 return {
  update(value) { if (value !== text) { text = value; fit(); } },
  destroy() { destroyed = true; observer.disconnect(); document.fonts.removeEventListener('loadingdone', fit); span.remove(); }
 };
};

// Find a suffix just larger than the card before measuring individual
// graphemes. Long dictations should never require laying out pages of text.
const segmenter = new Intl.Segmenter(undefined, {granularity:'grapheme'});
export function fittingTail(text:string, fits:(candidate:string)=>boolean):string {
 let sample = text;
 if (text.length > 512) {
  const segments = segmenter.segment(text);
  for (let size=512; size<text.length; size*=2) {
   const start = segments.containing(text.length-size)?.index ?? 0;
   const candidate = text.slice(start);
   if (!fits(candidate)) {
    sample = candidate;
    break;
   }
  }
 }
 if (sample === text && fits(text)) return text;
 const starts = Array.from(segmenter.segment(sample), part => part.index);
 let lo = 0, hi = starts.length;
 const suffix = (count:number) => count ? '\u2026 ' + sample.slice(starts[starts.length-count]).trimStart() : '\u2026';
 while (lo < hi) {
  const count = Math.ceil((lo + hi) / 2);
  if (fits(suffix(count))) lo = count; else hi = count - 1;
 }
 return suffix(lo);
}
