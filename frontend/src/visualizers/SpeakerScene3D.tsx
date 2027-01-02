// The listening field. Visualisation only: Three.js draws what the engine reports (speaker layout,
// per-channel levels, the orbit phase). It never processes audio. Speakers are clickable for their
// exact placement and live level; the view buttons move the camera to a plan, front or side view.

import { ObjectMarkers } from "./scene/ObjectMarkers";
import { SpaceParts } from "./scene/SpaceParts";
import { Canvas, useFrame, useThree } from "@react-three/fiber";
import { OrbitControls } from "@react-three/drei";
import { useEffect, useRef, useState } from "react";
import * as THREE from "three";
import { useDpr } from "../hooks/useDpr";
import { useWin, winOf } from "../hooks/useWin";
import { channelNames } from "../lib/format";
import { customSpeakerInfo, speakerInfo } from "../lib/sceneGeometry";
import { actions } from "../lib/store";
import { activeCustomLayout, useStore } from "../lib/store";
import { Listener } from "./scene/Listener";
import { OrbitSource } from "./scene/Orbit";
import { Speaker } from "./scene/Speaker";
import { startDeclutter } from "./scene/declutter";
import { OverlayContext } from "./scene/overlay";
import { Stage } from "./scene/Stage";
import { SplitPanes } from "./SplitPanes";

export type View = "perspective" | "top" | "front" | "side" | "head" | "split";

/** What the panel header and the view keys ask of the scene. */
export interface SceneOptions {
  view: View;
  /** Changes each time a view key is pressed, so the camera returns even to the view it is already on. */
  nonce: number;
  waves: boolean;
  labels: boolean;
  spin: boolean;
  /** Camera distance against the preset: below 1 is closer. */
  zoom: number;
}

const VIEWS: Record<View, [number, number, number]> = {
  perspective: [0, 6.4, 6.6],
  split: [0, 6.4, 6.6],
  top: [0, 10.5, 0.01],
  front: [0, 1.9, 8],
  side: [8, 2.3, 0],
  head: [1.35, 1.6, -1.15],
};
const TARGET = new THREE.Vector3(0, 0.2, -0.3);
/** Where the camera looks for each view; the head close-up looks at the head, the rest at the room. */
const LOOK: Record<View, THREE.Vector3> = {
  perspective: TARGET, split: TARGET, top: TARGET, front: TARGET, side: TARGET, head: new THREE.Vector3(0, 1.5, 0),
};

/** Glide the camera to a preset view; any drag by the user cancels the glide. */
function CameraRig({ view, nonce, scale }: { view: View; nonce: number; scale: number }) {
  const camera = useThree((s) => s.camera);
  const controls = useThree((s) => s.controls) as { update?: () => void; addEventListener?: (e: string, f: () => void) => void; removeEventListener?: (e: string, f: () => void) => void } | null;
  const goal = useRef<THREE.Vector3 | null>(null);
  const look = useRef<THREE.Vector3 | null>(null);

  useEffect(() => {
    goal.current = new THREE.Vector3(...VIEWS[view]).multiplyScalar(view === "head" ? Math.min(scale, 1.6) : scale);
    look.current = LOOK[view].clone();
  }, [view, nonce, scale]);

  useEffect(() => {
    const stop = () => { goal.current = null; look.current = null; };
    controls?.addEventListener?.("start", stop);
    return () => controls?.removeEventListener?.("start", stop);
  }, [controls]);

  useFrame((_, dt) => {
    if (!goal.current) return;
    const k = 1 - Math.exp(-dt * 4);
    camera.position.lerp(goal.current, k);
    const ctl = controls as { target?: THREE.Vector3 } | null;
    if (look.current && ctl?.target) ctl.target.lerp(look.current, k);
    controls?.update?.();
    if (camera.position.distanceTo(goal.current) < 0.03) {
      goal.current = null;
      look.current = null;
    }
  });
  return null;
}

/** Draws the scene on the second screen's own frames; the 3D library only knows the main window's. */
export function Frames({ win }: { win: Window }) {
  const advance = useThree((s) => s.advance);
  useEffect(() => {
    const t0 = performance.now();
    let raf = 0;
    const loop = () => { advance((performance.now() - t0) / 1000, false); raf = win.requestAnimationFrame(loop); };
    raf = win.requestAnimationFrame(loop);
    return () => win.cancelAnimationFrame(raf);
  }, [advance, win]);
  return null;
}

export default function SpeakerScene3D({ view, nonce, waves, labels, spin, zoom }: SceneOptions) {
  const mode = useStore((s) => s.mode);
  const virtual = mode.kind === "virtualSurround";
  const outLayout = useStore((s) => s.track?.outputLayout ?? (s.mode.kind === "upmix" ? s.mode.layout : "stereo"));
  // Virtual surround renders 5.1 or 7.1 feeds to a stereo stream: show the virtual speakers.
  const objectsHp = mode.kind === "objects" && mode.target === "headphones";
  const layout = mode.kind === "virtualSurround" ? mode.layout : outLayout;
  // Objects to headphones has no loudspeakers to draw: the sources are the scene.
  const names = objectsHp ? [] : channelNames(layout);
  const custom = useStore((s) => activeCustomLayout(s));
  const customSelected = useStore((s) => s.layoutSelected);
  const customInfos = custom?.speakers.map((sp) => customSpeakerInfo(sp));
  // How far the camera stands back so the whole array is in frame: the farthest or highest speaker sets it.
  const frameScale = customInfos ? Math.min(4, Math.max(1, Math.max(...customInfos.map((i) => Math.max(Math.hypot(i.position[0], i.position[2]), i.position[1] * 0.9))) / 3.2)) : 1;
  const headphones = mode.kind === "virtualSurround" || mode.kind === "binauralOrbit" || objectsHp || (mode.kind === "space3d" && mode.target === "headphones");
  const rotating = mode.kind === "space3d" && mode.motion === "rotate";

  const win = useWin();
  const away = win !== window;
  const dpr = Math.min(2, Math.max(1, useDpr()));
  const overlay = useRef<HTMLDivElement>(null);
  const wrap = useRef<HTMLDivElement>(null);
  const [compact, setCompact] = useState(false);
  useEffect(() => {
    const el = wrap.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new (winOf(el).ResizeObserver)(([e]) => setCompact(e.contentRect.height < 560 || e.contentRect.width < 720));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  useEffect(() => (overlay.current ? startDeclutter(overlay.current) : undefined), []);
  const [recentre, setRecentre] = useState(0);
  const [selected, setSelected] = useState<string | null>(null);

  const arrayOn = custom !== null;
  useEffect(() => setRecentre((n) => n + 1), [arrayOn]);

  // A layout change can remove the selected speaker.
  useEffect(() => {
    if (selected && !names.includes(selected)) setSelected(null);
  }, [names, selected]);

  const split = view === "split";
  const flat = customInfos ?? names.map((n) => speakerInfo(n, layout));
  return (
    <div ref={wrap} className="relative h-full w-full">
      <div className="absolute inset-y-0 left-0" style={{ right: split ? 232 : 0 }}>
      <Canvas
        dpr={dpr} frameloop={away ? "never" : "always"} resize={{ polyfill: win.ResizeObserver }} className="scene-canvas" gl={{ antialias: true, alpha: false }}
        camera={{ position: VIEWS.perspective, fov: 40, near: 0.1, far: 80 }}
        style={{ width: "100%", height: "100%" }}
        onPointerMissed={() => { setSelected(null); if (custom) actions.layoutSelect(null); }}
        role="group"
        aria-label="Listening field: speaker layout, per-channel levels and source trajectory"
      >
        {away && <Frames win={win} />}
        <OverlayContext.Provider value={overlay}>
        <Stage layout={layout} names={names} virtual={virtual} infos={customInfos} />
        <Listener headphones={headphones} />
        {custom
          ? custom.speakers.map((sp, i) => (
              <Speaker
                key={sp.id} name={sp.name} index={i} layout="custom" virtual={false} custom={sp}
                selected={customSelected === sp.id} showWaves={false} showLabels={labels}
                onSelect={() => actions.layoutSelect(customSelected === sp.id ? null : sp.id)} onClose={() => actions.layoutSelect(null)}
                onDragStart={() => { actions.layoutSelect(sp.id); actions.layoutBeginEdit(); }}
                onDragTo={(p) => actions.layoutPatch(sp.id, p, false)}
              />
            ))
          : names.map((n, i) => (
              <Speaker
                key={`${layout}-${n}`} name={n} index={i} layout={layout} virtual={virtual}
                selected={!split && selected === n} showWaves={waves} showLabels={labels}
                onSelect={(name) => setSelected((cur) => (cur === name ? null : name))} onClose={() => setSelected(null)}
              />
            ))}
        {(mode.kind === "orbit" || mode.kind === "binauralOrbit" || rotating) && <OrbitSource binaural={mode.kind !== "orbit"} />}
        {mode.kind === "space3d" && !rotating && <SpaceParts mode={mode} labels={labels} />}
        <ObjectMarkers />
        <OrbitControls
          makeDefault enablePan={false} target={TARGET} minDistance={1.2} maxDistance={18}
          minPolarAngle={0.04} maxPolarAngle={1.5} enableDamping dampingFactor={0.08}
          autoRotate={spin} autoRotateSpeed={0.7}
        />
        <CameraRig view={view} nonce={nonce + recentre} scale={frameScale * zoom} />
        </OverlayContext.Provider>
      </Canvas>
      <div ref={overlay} data-compact={compact} className="scene-overlay pointer-events-none absolute inset-0 isolate overflow-hidden" />
      </div>
      {split && <SplitPanes speakers={flat} selected={custom ? (custom.speakers.find((x) => x.id === customSelected)?.name ?? null) : selected} onSelect={(n) => { if (custom) actions.layoutSelect(n ? custom.speakers.find((x) => x.name === n)?.id ?? null : null); else setSelected(n); }} />}
    </div>
  );
}
