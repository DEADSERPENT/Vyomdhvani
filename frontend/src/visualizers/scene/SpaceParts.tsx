// The parts of the 3D mode in the listening field: a ball for each, with a dashed height line, a shadow on the floor and
// its name. The front part (the centre, or the first overhead part) wears the orange ring.

import { Html, Line } from "@react-three/drei";
import { useFrame } from "@react-three/fiber";
import { useRef } from "react";
import * as THREE from "three";
import { C } from "../../lib/colors";
import { EAR_HEIGHT_M, polar } from "../../lib/sceneGeometry";
import { spaceParts, type Part } from "../../lib/spatial";
import type { SpaceMode } from "../../services/types";
import { useOverlay } from "./overlay";

const RADIUS = 2.4;
const COLOUR: Record<Part["kind"], string> = { centre: "#e8836a", front: C.amber, around: "#8f9be0", above: "#c583c0" };

/** Where a part sits: the distance knob pushes the scene out, and elevation lifts it above ear level. */
function place(p: Part, distance: number): [number, number, number] {
  const r = RADIUS * Math.sqrt(distance);
  const el = (p.elevation * Math.PI) / 180;
  const [x, , z] = polar(p.azimuth, r * Math.cos(el));
  return [x, EAR_HEIGHT_M * 0.55 + r * Math.sin(el), z];
}

function Ball({ part, index, mode, selected, labels }: { part: Part; index: number; mode: SpaceMode; selected: boolean; labels: boolean }) {
  const group = useRef<THREE.Group>(null);
  const overlay = useOverlay();
  const colour = COLOUR[part.kind];
  const [x, y, z] = place(part, mode.distance);

  // Drift sways the parts slowly, by the same rule as the engine.
  useFrame(({ clock }) => {
    if (!group.current) return;
    if (mode.motion !== "drift") { group.current.rotation.y = 0; return; }
    group.current.rotation.y = -((8 * Math.PI) / 180) * Math.sin((2 * Math.PI * clock.elapsedTime) / 13 + 1.7 * index);
  });

  return (
    <group ref={group}>
      <mesh position={[x, y, z]}>
        <sphereGeometry args={[0.13, 24, 16]} />
        <meshStandardMaterial color={colour} emissive={colour} emissiveIntensity={0.55} roughness={0.35} />
      </mesh>
      <mesh position={[x, y, z]}>
        <sphereGeometry args={[selected ? 0.22 : 0.25, 24, 16]} />
        <meshBasicMaterial color={selected ? C.signal : colour} transparent opacity={selected ? 0.3 : 0.1} depthWrite={false} />
      </mesh>
      <Line points={[[x, 0.02, z], [x, y, z]]} color={colour} dashed dashSize={0.07} gapSize={0.06} lineWidth={1} transparent opacity={0.55} />
      <mesh position={[x, 0.02, z]} rotation={[-Math.PI / 2, 0, 0]}>
        <circleGeometry args={[0.15, 24]} />
        <meshBasicMaterial color={colour} transparent opacity={0.22} depthWrite={false} />
      </mesh>
      {labels && (
        <Html position={[x + (x > 0.1 ? 0.62 : -0.62), y, z]} center portal={overlay} style={{ pointerEvents: "none" }}>
          <span className="scene-label label whitespace-nowrap rounded-[3px] border border-rule-strong bg-ink/85 px-1.5 py-0.5 text-bone">{part.name}</span>
        </Html>
      )}
    </group>
  );
}

export function SpaceParts({ mode, labels }: { mode: SpaceMode; labels: boolean }) {
  const parts = spaceParts(mode);
  const lead = parts.find((p) => p.kind === "above")?.name ?? "Centre";
  return (
    <group>
      {parts.map((p, i) => <Ball key={p.name} part={p} index={i} mode={mode} selected={p.name === lead} labels={labels} />)}
    </group>
  );
}
