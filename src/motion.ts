let system: MediaQueryList | undefined;

// True when animation should be reduced: the system asks for it and the user
// has not chosen "Always show effects" (App sets data-effects on the root).
export function reducedMotion() {
  if (document.documentElement.dataset.effects === 'always') return false;
  return (system ??= matchMedia('(prefers-reduced-motion: reduce)')).matches;
}
