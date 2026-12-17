# Accessibility audit

What was checked, how, what was found and fixed, and what has not been checked. Repeat it with
`npm run build && npx vite preview --port 1421` and `node scripts/a11y-audit.mjs` in `frontend/`
(needs Chrome; it exits non-zero on any serious or critical finding, any control without a keyboard focus
indicator, or a dialog that does not manage focus).

## Method

- **axe-core 4.x**, rules for WCAG 2.0, 2.1 and 2.2 levels A and AA plus best practice, run in Chrome on all ten
  pages (Bench, Library, Spatial, EQ, DSP, Mastering, Devices, Export, Guide, Settings) and on the About dialog,
  with a track loaded, the library populated and stems exported so each page has real content.
- **Keyboard**: every visible, enabled control (485 across the pages) is focused programmatically and must take
  focus and show an outline or shadow. Controls reachable only by pointer would fail.
- **Contrast**: computed from the theme's actual colour values and held by a test (`src/lib/contrast.test.ts`).
- **Dialog**: the About dialog must be labelled, modal, take focus when opened, keep Tab inside, close on Escape and
  return focus.

## Result

0 violations on all pages, 0 keyboard problems, dialog passes.

| Found at first | Fix |
|---|---|
| Bench signal-path buttons: an `aria-label` that did not contain the visible text (WCAG 2.5.3), 8 buttons | removed, the visible text is the name |
| Spatial: `aria-label` on a `div` with no role | `role="group"` |
| Devices: description lists with `div > div` children and `dt` outside a `dl` (9 nodes) | restructured into valid lists |
| Devices: channel pads named differently from their visible text | the visible text is part of the name; the full speaker name added for screen readers |
| About dialog: focus stayed behind it | focus moves in, Tab is trapped, focus is returned on close |
| Form fields: border contrast 2.0:1 where the border is the only boundary (WCAG 1.4.11) | lighter field border, 3.9:1 on panels |

Text colours all read at 4.9:1 or better (bone 14:1, dim bone 7.1:1, muted text 4.9:1, signal 5.8:1) on both surfaces.

## Features that support accessibility

Findings in the Mastering lab use a word (OK, Check, Fix, Info) and an icon as well as colour. The reduced-motion
setting (Settings) and the Windows preference both turn off transitions and pulsing. Every action has a labelled
button; shortcuts (1 to 0 for pages, Space or K, J and L, Ctrl+S and Ctrl+O) never replace a control.

## Not checked

- **Screen reader use.** No NVDA, JAWS or Narrator session has been run. Automated rules cannot tell whether the
  reading order and announcements make sense in practice.
- **The 3D listening field and the canvases** (waveform, EQ curve, spectrum, vectorscope, spectrogram) are labelled
  as images or groups but cannot be explored non-visually. Speaker values are available as text in the speaker
  table and inspector; the live visualisers have numeric readouts (correlation, balance, levels) beside them.
- **Contrast of 428 elements** that axe reports as "needs review" (text over semi-transparent layers). The theme's
  colour pairs were measured directly instead, as above; individual overlays were not.
- **Zoom and text resizing** at 200% and Windows high-contrast mode were not tested.
- Windows 10 (the user's own check).
