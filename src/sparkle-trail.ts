import { star } from './orb-art';

// Render the recorder's completion stars once. Only opacity and transform
// change while a star is in flight, with no frame loop while the mouse rests.
function sprite(blue: boolean) {
  const canvas = document.createElement('canvas');
  canvas.className = 'pointer-sparkle';
  canvas.setAttribute('aria-hidden', 'true');
  canvas.width = canvas.height = 48;
  const c = canvas.getContext('2d');
  if (c) {
    c.scale(2, 2);
    c.fillStyle = blue ? '#249dff' : '#ed9d2b';
    c.shadowColor = blue ? '#249dff95' : '#ffbd4980';
    c.shadowBlur = 6;
    star(c, 12, 12, 6);
    c.shadowBlur = 0;
    c.fillStyle = blue ? '#dff6ff' : '#fffbea';
    star(c, 12, 12, 3.7);
  }
  return canvas;
}

export function sparkleTrail(workspace: HTMLElement) {
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const pool: HTMLCanvasElement[] = [];
  const animations: Animation[] = [];
  let index = 0;
  let last: { x: number; y: number; time: number } | null = null;

  function emit(x: number, y: number) {
    if (!pool[index]) {
      const canvas = sprite(index % 4 === 2);
      pool.push(canvas);
      workspace.append(canvas);
    }
    const canvas = pool[index];
    animations[index]?.cancel();
    const left = x - 12 + Math.random() * 6 - 3;
    const top = y - 12 + Math.random() * 6 - 3;
    const size = 0.55 + Math.random() * 0.48;
    const at = (rise: number, scale: number) =>
      `translate(${left}px, ${top - rise}px) scale(${scale})`;
    animations[index] = canvas.animate([
      { opacity: 0, transform: at(0, 0.25) },
      { opacity: 0.86, transform: at(2, size), offset: 0.18 },
      { opacity: 0, transform: at(10, 0.1) },
    ], 330);
    index = (index + 1) % 12;
  }

  function reset() {
    last = null;
    for (const animation of animations) animation.cancel();
  }

  function move(e: PointerEvent) {
    if (reduced.matches || e.pointerType !== 'mouse' || e.buttons || document.hidden) {
      last = null;
      return;
    }
    const { clientX: x, clientY: y, timeStamp: time } = e;
    if (last && time - last.time < 180) {
      const dx = x - last.x, dy = y - last.y;
      const distance = Math.hypot(dx, dy);
      if (distance < 14) return;
      // Interpolate sparse mouse events, but never bridge a cursor jump.
      const count = Math.min(3, Math.floor(distance / 14));
      if (distance <= 84) {
        for (let i = 0; i < count; i++) emit(last.x + dx * i / count, last.y + dy * i / count);
      }
    }
    last = { x, y, time };
  }

  workspace.addEventListener('pointermove', move);
  workspace.addEventListener('pointerleave', reset);
  window.addEventListener('blur', reset);
  reduced.addEventListener('change', reset);
  return {
    destroy() {
      workspace.removeEventListener('pointermove', move);
      workspace.removeEventListener('pointerleave', reset);
      window.removeEventListener('blur', reset);
      reduced.removeEventListener('change', reset);
      reset();
      for (const canvas of pool) canvas.remove();
    },
  };
}
