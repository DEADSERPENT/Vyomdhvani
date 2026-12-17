// Object mode in the 3D scene: each source is a small sphere where it is placed, tied to the listener by a thin line.
// Muted sources are dimmed, the LFE source (no direction) is not drawn. Moves with the listener turn.

import { Html } from "@react-three/drei";
import { useMemo } from "react";
import { useDispose } from "./dispose";
import * as THREE from "three";
import { C } from "../../lib/colors";
import { objectNames, scenePosition } from "../../lib/objects";
import { useStore } from "../../lib/store";
import { EAR_HEIGHT_M } from "../../lib/sceneGeometry";

function Line({ to, color, opacity }: { to: [number, number, number]; color: string; opacity: number }) {
  const geometry = useMemo(() => new THREE.BufferGeometry().setFromPoints([new THREE.Vector3(0, EAR_HEIGHT_M, 0), new THREE.Vector3(...to)]), [to]);
  useDispose(geometry);
  return (
    <line>
      <primitive object={geometry} attach="geometry" />
      <lineBasicMaterial color={color} transparent opacity={opacity} />
    </line>
  );
}

export function ObjectMarkers() {
  const mode = useStore((s) => s.mode);
  if (mode.kind !== "objects") return null;
  const names = objectNames(mode.objects.length);
  return (
    <group>
      {mode.objects.map((o, i) => {
        if (o.lfe) return null;
        const pos = scenePosition({ ...o, azimuth: o.azimuth - mode.listenerYaw });
        const color = o.mute ? C.mute : C.oxide;
        return (
          <group key={i}>
            <Line to={pos} color={color} opacity={o.mute ? 0.15 : 0.35} />
            <mesh position={pos}>
              <sphereGeometry args={[0.16, 24, 16]} />
              <meshStandardMaterial color={color} emissive={color} emissiveIntensity={o.mute ? 0.05 : 0.6} transparent opacity={o.mute ? 0.45 : 1} />
            </mesh>
            <Html position={[pos[0], pos[1] + 0.32, pos[2]]} center style={{ pointerEvents: "none" }}>
              <span className="label whitespace-nowrap text-bone">{i + 1} {names[i]}</span>
            </Html>
          </group>
        );
      })}
    </group>
  );
}
