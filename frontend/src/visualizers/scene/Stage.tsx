// The room: lights, fog, a lit floor disc with angle rings, and a guide line from the listener to
// each speaker. The guide brightens with that channel's real level.

import { Html, Line } from "@react-three/drei";
import { useFrame } from "@react-three/fiber";
import { useMemo, useRef } from "react";
import { useDispose } from "./dispose";
import * as THREE from "three";
import { C } from "../../lib/colors";
import { angleTicks, EAR_HEIGHT_M, levelFromDb, polar, speakerInfo, type SpeakerInfo } from "../../lib/sceneGeometry";
import { store } from "../../lib/store";
import { useOverlay } from "./overlay";

export const BACKGROUND = "#0d0c0a";

const circle = (r: number, n = 160): [number, number, number][] =>
  Array.from({ length: n + 1 }, (_, i) => {
    const a = (i / n) * Math.PI * 2;
    return [r * Math.sin(a), 0.004, -r * Math.cos(a)];
  });

function useFloorTexture() {
  const texture = useMemo(() => {
    const c = document.createElement("canvas");
    c.width = c.height = 512;
    const g = c.getContext("2d")!;
    const grad = g.createRadialGradient(256, 256, 0, 256, 256, 256);
    grad.addColorStop(0, "rgba(255,90,54,0.20)");
    grad.addColorStop(0.28, "rgba(233,228,216,0.07)");
    grad.addColorStop(0.7, "rgba(233,228,216,0.025)");
    grad.addColorStop(1, "rgba(0,0,0,0)");
    g.fillStyle = grad;
    g.fillRect(0, 0, 512, 512);
    const t = new THREE.CanvasTexture(c);
    t.colorSpace = THREE.SRGBColorSpace;
    return t;
  }, []);
  useDispose(texture);
  return texture;
}

function GuideLine({ name, index, layout, virtual }: { name: string; index: number; layout: string; virtual: boolean }) {
  const info = useMemo(() => speakerInfo(name, layout), [name, layout]);
  const mat = useRef<THREE.Material & { opacity: number }>(null);
  const smooth = useRef(0);
  useFrame((_, dt) => {
    const s = store.get().status;
    let target = 0;
    if (s?.state === "playing") target = virtual ? levelFromDb(Math.max(...s.peaksDb)) * 0.6 : levelFromDb(s.peaksDb[index] ?? -120);
    smooth.current = target > smooth.current ? target : Math.max(target, smooth.current - dt * 1.4);
    if (mat.current) mat.current.opacity = 0.12 + smooth.current * 0.7;
  });
  if (!info.directional) return null;
  const [x, , z] = info.position;
  return (
    <Line
      points={[[0, 0.012, 0], [x, 0.012, z]]} color={C.signal} lineWidth={1.1} transparent
      ref={(l) => { mat.current = (l?.material ?? null) as never; }}
    />
  );
}

export function Stage({ layout, names, virtual, infos }: { layout: string; names: string[]; virtual: boolean; infos?: SpeakerInfo[] }) {
  const portal = useOverlay();
  const floor = useFloorTexture();
  const ticks = useMemo(() => angleTicks(30), []);
  return (
    <>
      <color attach="background" args={[BACKGROUND]} />
      <fog attach="fog" args={[BACKGROUND, 13, 30]} />
      <hemisphereLight args={["#cfc8b8", "#14120f", 0.55]} />
      <directionalLight position={[4, 9, 6]} intensity={1.1} color="#fff2e0" />
      <pointLight position={[0, 3.2, 0]} intensity={14} distance={9} color="#ff8a66" />
      <pointLight position={[-6, 3, -5]} intensity={6} distance={14} color="#6fcdbf" />

      {/* lit floor disc and its pool of light */}
      <mesh rotation={[-Math.PI / 2, 0, 0]} position={[0, -0.002, 0]}>
        <circleGeometry args={[6.2, 96]} />
        <meshBasicMaterial map={floor} transparent depthWrite={false} />
      </mesh>
      <mesh rotation={[-Math.PI / 2, 0, 0]} position={[0, -0.01, 0]}>
        <circleGeometry args={[14, 64]} />
        <meshStandardMaterial color="#100f0c" roughness={0.9} metalness={0.1} />
      </mesh>

      {[1, 2, 3, 4, 5].map((r) => (
        <Line key={r} points={circle(r)} color={r === 3 ? C.boneDim : C.ruleStrong} lineWidth={r === 3 ? 1.4 : 0.8} transparent opacity={r === 3 ? 0.8 : 0.45} />
      ))}
      {ticks.map((d) => (
        <Line key={d} points={[polar(d, 0.45, 0.004), polar(d, 5, 0.004)]} color={C.rule} lineWidth={0.8} transparent opacity={0.7} />
      ))}
      {[0, 90, 180, 270].map((d) => (
        <Html key={d} portal={portal} position={polar(d, 5.4)} center style={{ pointerEvents: "none" }}>
          <span className="label num">{d === 0 ? "FRONT" : `${d}°`}</span>
        </Html>
      ))}

      {/* ear-height reference ring around the listener */}
      <Line points={circle(0.42).map(([x, , z]) => [x, EAR_HEIGHT_M, z] as [number, number, number])} color={C.oxide} lineWidth={0.8} transparent opacity={0.25} />

      {infos
        ? infos.filter((i) => i.directional).map((i, k) => <Line key={k} points={[[0, EAR_HEIGHT_M, 0], i.position]} color={C.signal} lineWidth={1} transparent opacity={0.25} />)
        : names.map((n, i) => <GuideLine key={`${layout}-${n}`} name={n} index={i} layout={layout} virtual={virtual} />)}
    </>
  );
}
