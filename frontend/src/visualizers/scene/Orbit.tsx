// The moving source of the orbit modes, at the processor's real phase: a glowing ball with a particle
// trail, a path ring, a drop line to the floor (so elevation reads) and a stream of waves to the
// listener. The stereo-pan orbit also shows where the pan lands on the speaker arc.

import { Line } from "@react-three/drei";
import { useFrame } from "@react-three/fiber";
import { useMemo, useRef } from "react";
import { useDispose } from "./dispose";
import * as THREE from "three";
import { C } from "../../lib/colors";
import { EAR_HEIGHT_M, polar, SPEAKER_RADIUS_M } from "../../lib/sceneGeometry";
import { store } from "../../lib/store";
import { WaveStream } from "./Waves";

const R = 2.1;
const TRAIL = 48;
const HEAD = new THREE.Vector3(0, EAR_HEIGHT_M + 0.1, 0);

const ring = (r: number, y: number, n = 128): [number, number, number][] =>
  Array.from({ length: n + 1 }, (_, i) => {
    const a = (i / n) * Math.PI * 2;
    return [r * Math.sin(a), y, -r * Math.cos(a)];
  });

export function OrbitSource({ binaural }: { binaural: boolean }) {
  const pos = useRef(new THREE.Vector3(0, EAR_HEIGHT_M, -R));
  const ball = useRef<THREE.Mesh>(null);
  const halo = useRef<THREE.Mesh>(null);
  const drop = useRef<THREE.Mesh>(null);
  const marker = useRef<THREE.Mesh>(null);
  const history = useRef<THREE.Vector3[]>([]);
  const trailPositions = useMemo(() => new Float32Array(TRAIL * 3), []);
  const trailGeo = useMemo(() => {
    const g = new THREE.BufferGeometry();
    g.setAttribute("position", new THREE.BufferAttribute(trailPositions, 3));
    return g;
  }, [trailPositions]);
  useDispose(trailGeo);

  useFrame((state) => {
    const s = store.get();
    const m = s.mode;
    if (m.kind !== "orbit" && m.kind !== "binauralOrbit" && m.kind !== "space3d") return;
    const theta = s.status?.orbitPhase ?? 0;
    const elev = m.kind === "binauralOrbit" ? (m.elevationDeg * Math.PI) / 180 : m.kind === "space3d" ? (m.height * Math.PI) / 180 : 0;
    const x = R * Math.sin(theta) * Math.cos(elev);
    const z = -R * Math.cos(theta) * Math.cos(elev);
    const y = EAR_HEIGHT_M + R * Math.sin(elev) * 0.8;
    pos.current.set(x, y, z);
    ball.current?.position.copy(pos.current);
    if (halo.current) {
      halo.current.position.copy(pos.current);
      halo.current.scale.setScalar(1 + 0.25 * Math.sin(state.clock.elapsedTime * 4));
      halo.current.lookAt(state.camera.position);
    }
    if (drop.current) {
      drop.current.position.set(x, y / 2, z);
      drop.current.scale.set(1, y, 1);
    }

    // trail: the last positions, fading with age
    const h = history.current;
    h.unshift(pos.current.clone());
    if (h.length > TRAIL) h.length = TRAIL;
    for (let i = 0; i < TRAIL; i++) {
      const p = h[Math.min(i, h.length - 1)];
      trailPositions[i * 3] = p.x;
      trailPositions[i * 3 + 1] = p.y;
      trailPositions[i * 3 + 2] = p.z;
    }
    trailGeo.attributes.position.needsUpdate = true;

    if (m.kind === "orbit" && marker.current) {
      const p = m.depth * Math.sin(theta); // normalised pan in [-1, 1]; stereo speakers sit at +/-30 degrees
      const [mx, , mz] = polar(p * 30, SPEAKER_RADIUS_M);
      marker.current.position.set(mx, 0.03, mz);
    }
  });

  const accent = binaural ? C.signal : C.bone;
  return (
    <group>
      <Line points={ring(R, EAR_HEIGHT_M)} color={binaural ? C.oxide : C.boneDim} lineWidth={binaural ? 1.4 : 1} dashed={!binaural} dashSize={0.12} gapSize={0.1} transparent opacity={0.65} />

      <mesh ref={ball}>
        <sphereGeometry args={[0.13, 28, 20]} />
        <meshStandardMaterial color={accent} emissive={C.signal} emissiveIntensity={1.6} roughness={0.35} />
      </mesh>
      <mesh ref={halo}>
        <ringGeometry args={[0.2, 0.235, 40]} />
        <meshBasicMaterial color={C.signal} transparent opacity={0.6} side={THREE.DoubleSide} blending={THREE.AdditiveBlending} depthWrite={false} />
      </mesh>

      {/* vertical drop line to the floor, so height above the ear plane is readable */}
      <mesh ref={drop}>
        <cylinderGeometry args={[0.004, 0.004, 1, 6]} />
        <meshBasicMaterial color={C.signal} transparent opacity={0.35} depthWrite={false} />
      </mesh>

      <points geometry={trailGeo} frustumCulled={false}>
        <pointsMaterial color={C.signal} size={0.06} sizeAttenuation transparent opacity={0.55} blending={THREE.AdditiveBlending} depthWrite={false} />
      </points>

      <WaveStream from={pos} to={HEAD} getLevel={() => (store.get().status?.state === "playing" ? 0.85 : 0)} color={C.signal} seed={9} />

      {!binaural && (
        <mesh ref={marker} rotation={[-Math.PI / 2, 0, 0]}>
          <circleGeometry args={[0.16, 24]} />
          <meshBasicMaterial color={C.signal} />
        </mesh>
      )}
    </group>
  );
}
