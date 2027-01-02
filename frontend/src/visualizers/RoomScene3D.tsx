// The Studio's room in three dimensions. It draws where things are and lets them be dragged; the engine does the sound.
import { Html, Line, OrbitControls } from "@react-three/drei";
import { Canvas, useThree, type ThreeEvent } from "@react-three/fiber";
import { useEffect, useRef } from "react";
import * as THREE from "three";
import type { RoomItem } from "../components/Room";
import { useDpr } from "../hooks/useDpr";
import { useWin } from "../hooks/useWin";
import { C } from "../lib/colors";
import { EAR_HEIGHT_M } from "../lib/sceneGeometry";
import type { Listener as Ears } from "../lib/space";
import { Frames } from "./SpeakerScene3D";
import { startDeclutter } from "./scene/declutter";
import { Listener } from "./scene/Listener";
import { OverlayContext, useOverlay } from "./scene/overlay";
import { Stage } from "./scene/Stage";

type Spot = { x: number; y: number; z: number };
interface Props { reach: number; items: RoomItem[]; listener: Ears; listenerPicked: boolean; onPick: (id: string | null) => void; onMove: (id: string, to: Partial<Spot>) => void; onEnd: () => void }

/** The drawn floor is five units to its outer ring, whatever it stands for. */
const RADIUS = 5;
const toScene = (p: Spot, k: number): [number, number, number] => [p.x * k, EAR_HEIGHT_M + p.z * k, -p.y * k];

function Source({ item, k, onPick, onMove, onEnd }: { item: RoomItem; k: number } & Pick<Props, "onPick" | "onMove" | "onEnd">) {
  const portal = useOverlay();
  const { camera } = useThree();
  const controls = useThree((s) => s.controls) as { enabled: boolean } | null;
  const drag = useRef<{ up: boolean; off: THREE.Vector3 } | null>(null);
  const hit = useRef(new THREE.Vector3());
  const body = useWin().document.body;
  useEffect(() => () => { body.style.cursor = ""; }, [body]);
  const at = toScene(item.place, k);
  const plane = (up: boolean) => {
    const normal = up ? camera.getWorldDirection(new THREE.Vector3()).setY(0).normalize() : new THREE.Vector3(0, 1, 0);
    return new THREE.Plane().setFromNormalAndCoplanarPoint(normal, new THREE.Vector3(...at));
  };
  const take = (e: ThreeEvent<PointerEvent>, up: boolean) => {
    if (e.ray.intersectPlane(plane(up), hit.current)) drag.current = { up, off: new THREE.Vector3(...at).sub(hit.current) };
  };
  return (
    <>
      {item.way.length > 1 && <Line points={item.way.map((p) => toScene(p, k))} color={item.colour} lineWidth={item.picked ? 2.2 : 1.2} transparent opacity={item.picked ? 0.95 : 0.5} />}
      <Line points={[[at[0], 0.01, at[2]], at]} color={item.colour} lineWidth={1} transparent opacity={0.45} />
      <mesh rotation={[-Math.PI / 2, 0, 0]} position={[at[0], 0.012, at[2]]}><ringGeometry args={[0.1, 0.13, 32]} /><meshBasicMaterial color={item.colour} transparent opacity={0.6} /></mesh>
      {item.place.size * k > 0.34 && <mesh position={at}><sphereGeometry args={[(item.place.size * k) / 2, 32, 20]} /><meshBasicMaterial color={item.colour} transparent opacity={0.09} depthWrite={false} /></mesh>}
      <mesh
        position={at}
        onPointerOver={(e) => { e.stopPropagation(); body.style.cursor = "grab"; }}
        onPointerOut={() => { if (!drag.current) body.style.cursor = ""; }}
        onPointerDown={(e) => {
          e.stopPropagation();
          (e.target as unknown as Element).setPointerCapture?.(e.pointerId);
          onPick(item.id);
          take(e, e.shiftKey);
          if (controls) controls.enabled = false;
          body.style.cursor = "grabbing";
        }}
        onPointerMove={(e) => {
          const d = drag.current;
          if (!d) return;
          e.stopPropagation();
          if (d.up !== e.shiftKey) return take(e, e.shiftKey);
          if (!e.ray.intersectPlane(plane(d.up), hit.current)) return;
          const p = hit.current.add(d.off);
          onMove(item.id, d.up ? { z: (p.y - EAR_HEIGHT_M) / k } : { x: p.x / k, y: -p.z / k });
        }}
        onPointerUp={(e) => {
          if (!drag.current) return;
          e.stopPropagation();
          (e.target as unknown as Element).releasePointerCapture?.(e.pointerId);
          drag.current = null;
          if (controls) controls.enabled = true;
          body.style.cursor = "";
          onEnd();
        }}
      >
        <sphereGeometry args={[item.picked ? 0.2 : 0.17, 28, 18]} />
        <meshStandardMaterial color={item.colour} emissive={item.colour} emissiveIntensity={item.muted ? 0.05 : item.picked ? 0.8 : 0.45} transparent opacity={item.muted ? 0.45 : 1} />
      </mesh>
      <Html portal={portal} position={[at[0], at[1] + 0.36, at[2]]} center style={{ pointerEvents: "none" }}><span className="label whitespace-nowrap text-bone">{item.name}</span></Html>
    </>
  );
}

/** A narrow window looks wider, so that the whole floor and the marks around it are still in it. */
function Fit() {
  const { camera, size } = useThree();
  useEffect(() => {
    const c = camera as THREE.PerspectiveCamera;
    c.fov = (2 * Math.atan(Math.tan(Math.PI / 9) * Math.max(1, (1.5 * size.height) / Math.max(1, size.width))) * 180) / Math.PI;
    c.updateProjectionMatrix();
  }, [camera, size]);
  return null;
}

export default function RoomScene3D({ reach, items, listener, listenerPicked, onPick, onMove, onEnd }: Props) {
  const win = useWin(), away = win !== window;
  const dpr = Math.min(2, Math.max(1, useDpr()));
  const overlay = useRef<HTMLDivElement>(null);
  useEffect(() => (overlay.current ? startDeclutter(overlay.current) : undefined), []);
  const k = RADIUS / reach, rad = Math.PI / 180;
  return (
    <div className="relative h-full w-full">
      <Canvas
        dpr={dpr} frameloop={away ? "never" : "always"} resize={{ polyfill: win.ResizeObserver }} className="scene-canvas" gl={{ antialias: true, alpha: false }}
        camera={{ position: [0, 7.4, 9.2], fov: 40, near: 0.1, far: 80 }} style={{ width: "100%", height: "100%" }} onPointerMissed={() => onPick(null)}
        role="group" aria-label="The room in three dimensions"
      >
        {away && <Frames win={win} />}
        <Fit />
        <OverlayContext.Provider value={overlay}>
          <Stage layout="stereo" names={[]} virtual={false} />
          <group position={[listener.x * k, listener.z * k, -listener.y * k]}>
            {/* turned about the ears, not about the floor */}
            <group position={[0, EAR_HEIGHT_M, 0]} rotation={[listener.pitch * rad, -listener.yaw * rad, -listener.roll * rad, "YXZ"]}><group position={[0, -EAR_HEIGHT_M, 0]}><Listener headphones /></group></group>
            {listenerPicked && <mesh rotation={[-Math.PI / 2, 0, 0]} position={[0, 0.014, 0]}><ringGeometry args={[0.5, 0.54, 64]} /><meshBasicMaterial color={C.signal} /></mesh>}
          </group>
          {items.map((i) => <Source key={i.id} item={i} k={k} onPick={onPick} onMove={onMove} onEnd={onEnd} />)}
          <OrbitControls makeDefault enablePan={false} target={[0, 0.9, 0]} minDistance={2} maxDistance={18} minPolarAngle={0.04} maxPolarAngle={1.5} enableDamping dampingFactor={0.08} />
        </OverlayContext.Provider>
      </Canvas>
      <div ref={overlay} className="scene-overlay pointer-events-none absolute inset-0 isolate overflow-hidden" />
    </div>
  );
}
