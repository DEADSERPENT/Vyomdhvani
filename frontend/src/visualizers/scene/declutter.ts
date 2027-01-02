// Speaker labels are placed in 3D and projected, so two speakers that line up from the camera
// (front left behind front centre, the two side speakers seen edge-on) put their labels on top of
// each other. This nudges overlapping labels apart in screen space, front-most label stays put and
// the ones behind it move up, so every label stays readable from any camera angle.

const GAP = 3;
const LABEL = ".scene-label";

type Item = { el: HTMLElement; rect: DOMRect };

type Box = { left: number; right: number; top: number; bottom: number };

function intersects(a: Box, b: Box): boolean {
  return a.left < b.right + GAP && a.right > b.left - GAP && a.top < b.bottom + GAP && a.bottom > b.top - GAP;
}

/** Separate overlapping `.scene-label` elements inside `root`. Safe to call every few frames. */
export function declutterLabels(root: HTMLElement): void {
  const els = Array.from(root.querySelectorAll<HTMLElement>(LABEL));
  if (els.length < 2) {
    els.forEach((e) => { e.style.transform = ""; });
    return;
  }
  // Measure each label where the 3D projection put it.
  els.forEach((e) => { e.style.transform = ""; });
  const items: Item[] = els.map((el) => ({ el, rect: el.getBoundingClientRect() })).filter((i) => i.rect.width > 0);
  // Lowest on screen = nearest the viewer: it keeps its place, the rest move up around it.
  items.sort((a, b) => b.rect.bottom - a.rect.bottom);
  const placed: Box[] = [];
  for (const { el, rect } of items) {
    let dy = 0;
    const box = (): Box => ({ left: rect.left, right: rect.right, top: rect.top + dy, bottom: rect.bottom + dy });
    // At most one step per label already placed, so this always ends.
    for (let n = 0; n <= placed.length; n++) {
      const hit = placed.find((p) => intersects(box(), p));
      if (!hit) break;
      dy = hit.top - GAP - rect.height - rect.top;
    }
    if (dy !== 0) el.style.transform = `translateY(${dy.toFixed(1)}px)`;
    placed.push(box());
  }
}

/** Run the pass at ~15 Hz while the scene is mounted (the camera, and so the projection, can move any time). */
export function startDeclutter(root: HTMLElement): () => void {
  let frame = 0;
  const win = root.ownerDocument?.defaultView ?? window;
  const id = window.setInterval(() => {
    frame = win.requestAnimationFrame(() => declutterLabels(root));
  }, 66);
  return () => {
    window.clearInterval(id);
    win.cancelAnimationFrame(frame);
  };
}
