// One loudspeaker as a lit 3D object: cabinet, baffle, woofer cone, tweeter, glow ring and stand,
// turned to face the listener. Hover highlights it, click selects it and opens an info card with its
// real position and live level. Level drives the glow, the cone and the waves leaving the front.

import { useFrame, useThree } from "@react-three/fiber";
import { Edges, Html, RoundedBox } from "@react-three/drei";
import { useEffect, useMemo, useRef, useState } from "react";
import { useWin } from "../../hooks/useWin";
import * as THREE from "three";
import { C } from "../../lib/colors";
import { fromCartesian, type LayoutSpeaker } from "../../lib/layout";
import { customSpeakerInfo, EAR_HEIGHT_M, levelFromDb, speakerInfo, yawToFaceOrigin, type SpeakerInfo } from "../../lib/sceneGeometry";
import { store, useStore } from "../../lib/store";
import { useOverlay } from "./overlay";
import { WaveStream, Wavefronts } from "./Waves";

const HEAD = new THREE.Vector3(0, EAR_HEIGHT_M + 0.1, 0);

const fmtDeg = (v: number) => `${v > 0 ? "+" : ""}${v.toFixed(0)}°`;

function SpeakerCard({ info, index, virtual, outputCh, onClose }: { info: SpeakerInfo; index: number; virtual: boolean; outputCh?: number; onClose: () => void }) {
  const custom = outputCh !== undefined;
  const db = useStore((s) => (virtual || custom ? null : (s.status?.peaksDb[index] ?? -120)));
  const pct = db === null ? 0 : Math.round(levelFromDb(db) * 100);
  return (
    <div className="panel pointer-events-auto w-[236px] p-3 text-left" onPointerDown={(e) => e.stopPropagation()}>
      <div className="flex items-start justify-between gap-2">
        <div>
          <div className="fig">{info.name}</div>
          <div className="display-i text-[20px] leading-tight text-bone">{info.role}</div>
        </div>
        <button type="button" className="btn btn-ghost h-6 w-6 p-0" aria-label="Close speaker details" onClick={onClose}>×</button>
      </div>
      <dl className="m-0 mt-2 text-[12px]">
        {info.directional ? (
          <>
            <div className="flex justify-between py-0.5"><dt className="label">Azimuth</dt><dd className="num m-0 text-bone">{fmtDeg(info.azimuthDeg)}</dd></div>
            <div className="flex justify-between py-0.5"><dt className="label">Elevation</dt><dd className="num m-0 text-bone">{fmtDeg(info.elevationDeg)}</dd></div>
          </>
        ) : (
          <div className="flex justify-between py-0.5"><dt className="label">Direction</dt><dd className="m-0 text-amber">none (placed for show)</dd></div>
        )}
        <div className="flex justify-between py-0.5"><dt className="label">Distance</dt><dd className="num m-0 text-bone">{info.distanceM.toFixed(1)} m</dd></div>
        <div className="flex justify-between py-0.5">
          <dt className="label">{custom ? "Output channel" : "Output mask"}</dt>
          <dd className="num m-0 text-bone">{custom ? outputCh + 1 : `0x${info.maskBit.toString(16).toUpperCase()}`}</dd>
        </div>
        <div className="flex justify-between py-0.5">
          <dt className="label">Level</dt>
          <dd className="num m-0 text-bone">{custom ? "renders on export" : virtual ? "virtual feed" : db !== null && db > -100 ? `${db.toFixed(1)} dBFS` : "silent"}</dd>
        </div>
      </dl>
      {!virtual && !custom && (
        <div className="mt-2 h-[3px] bg-rule" aria-hidden>
          <div className="h-full bg-signal" style={{ width: `${pct}%` }} />
        </div>
      )}
      {virtual && <p className="m-0 mt-2 text-[11px] text-mute">Virtual speaker, rendered to headphones.</p>}
    </div>
  );
}

/** This speaker's real output level, in dB, from the engine's per-channel peaks. */
function LevelTag({ index, fallback }: { index: number; fallback: string }) {
  const db = useStore((st) => (st.status?.state === "playing" ? (st.status.peaksDb[index] ?? -120) : -120));
  return <>{db > -100 ? `${db.toFixed(0)} dB` : fallback}</>; // short while idle: the full role is in the card you open by clicking
}

const signedDeg = (v: number) => `${v > 0 ? "+" : v < 0 ? "\u2212" : ""}${Math.abs(v).toFixed(0)}\u00B0`;

export function Speaker({
  name, index, layout, virtual, selected, showWaves, showLabels, onSelect, onClose, custom, onDragStart, onDragTo,
}: {
  name: string; index: number; layout: string; virtual: boolean; selected: boolean;
  showWaves: boolean; showLabels: boolean; onSelect: (name: string) => void; onClose: () => void;
  /** A speaker from the layout editor; it then ignores `layout`/`index` and can be dragged. */
  custom?: LayoutSpeaker;
  onDragStart?: () => void;
  onDragTo?: (p: { azimuthDeg: number; elevationDeg: number; distanceM: number }) => void;
}) {
  const portal = useOverlay();
  const { camera } = useThree();
  const controls = useThree((st) => st.controls) as { enabled: boolean } | null;
  const drag = useRef<{ plane: THREE.Plane; hit: THREE.Vector3 } | null>(null);
  const info = useMemo(() => (custom ? customSpeakerInfo(custom) : speakerInfo(name, layout)), [name, layout, custom]);
  const lfe = custom ? custom.kind === "sub" : name === "LFE";
  const editable = custom !== undefined && onDragTo !== undefined;
  const yaw = useMemo(() => yawToFaceOrigin(info.position), [info]);
  const [hover, setHover] = useState(false);
  const level = useRef(0);
  const shape = useRef(0);
  const cone = useRef<THREE.Mesh>(null);
  const glow = useRef<THREE.MeshBasicMaterial>(null);
  const cap = useRef<THREE.MeshStandardMaterial>(null);
  const accent = lfe ? C.amber : C.signal;

  const [w, h, d] = lfe ? [0.52, 0.52, 0.52] : [0.4, 0.7, 0.32];
  const front = d / 2 + 0.002;
  const wooferR = lfe ? 0.2 : 0.125;

  // Where the waves start: just in front of the speaker face.
  const origin = useMemo(() => {
    const dir = new THREE.Vector3(-info.position[0], 0, -info.position[2]).normalize();
    return new THREE.Vector3(...info.position).addScaledVector(dir, 0.3);
  }, [info]);

  const body = useWin().document.body;
  useEffect(() => () => { body.style.cursor = ""; }, [body]);

  useFrame((_, dt) => {
    const s = store.get();
    let target: number;
    if (custom) target = 0; // an array under design has no live signal
    else if (s.channelTest?.channelIndex === index && !virtual) target = 1;
    else if (s.status?.state !== "playing") target = 0;
    else if (virtual) target = levelFromDb(Math.max(...(s.status?.peaksDb ?? [-120]))) * 0.85;
    else target = levelFromDb(s.status?.peaksDb[index] ?? -120);
    level.current = target > level.current ? target : Math.max(target, level.current - dt * 1.5);
    const k = level.current;
    if (cone.current) cone.current.position.z = front - 0.005 + k * 0.022;
    const shaped = Math.pow(k, 1.6);
    shape.current = shaped;
    if (glow.current) glow.current.opacity = 0.12 + shaped * 0.88 + (hover || selected ? 0.25 : 0);
    if (cap.current) cap.current.emissiveIntensity = 0.1 + shaped * 2.4;
  });

  const opacity = virtual ? 0.42 : 1;
  const bodyColor = selected || hover ? "#4a463d" : "#34312a";

  return (
    <>
      <group
        position={info.position} rotation={[0, yaw, 0]}
        onPointerOver={(e) => { e.stopPropagation(); setHover(true); body.style.cursor = editable ? "grab" : "pointer"; }}
        onPointerOut={() => { setHover(false); body.style.cursor = drag.current ? "grabbing" : ""; }}
        onClick={(e) => { e.stopPropagation(); onSelect(name); }}
        onPointerDown={editable ? (e) => {
          e.stopPropagation();
          (e.target as unknown as { setPointerCapture?: (id: number) => void }).setPointerCapture?.(e.pointerId);
          const normal = camera.getWorldDirection(new THREE.Vector3());
          drag.current = { plane: new THREE.Plane().setFromNormalAndCoplanarPoint(normal, new THREE.Vector3(...info.position)), hit: new THREE.Vector3() };
          if (controls) controls.enabled = false;
          body.style.cursor = "grabbing";
          onDragStart?.();
        } : undefined}
        onPointerMove={editable ? (e) => {
          const d = drag.current;
          if (!d) return;
          e.stopPropagation();
          if (!e.ray.intersectPlane(d.plane, d.hit)) return;
          const p = fromCartesian({ x: d.hit.x, y: d.hit.y - EAR_HEIGHT_M, z: d.hit.z });
          if (p.distanceM < 0.3) return;
          const step = e.shiftKey ? 0.1 : 1;
          const round = (v: number, q: number) => +(Math.round(v / q) * q).toFixed(2);
          onDragTo?.({ azimuthDeg: round(p.azimuthDeg, step), elevationDeg: round(p.elevationDeg, step), distanceM: Math.min(20, Math.max(0.5, round(p.distanceM, 0.1))) });
        } : undefined}
        onPointerUp={editable ? (e) => {
          if (!drag.current) return;
          e.stopPropagation();
          (e.target as unknown as { releasePointerCapture?: (id: number) => void }).releasePointerCapture?.(e.pointerId);
          drag.current = null;
          if (controls) controls.enabled = true;
          body.style.cursor = hover ? "grab" : "";
        } : undefined}
      >
        {/* cabinet */}
        <RoundedBox args={[w, h, d]} radius={0.03} smoothness={4} castShadow>
          <meshStandardMaterial color={bodyColor} metalness={0.45} roughness={0.5} transparent={virtual} opacity={opacity} />
          <Edges threshold={20} color={selected ? C.signal : "#8f8a7b"} />
        </RoundedBox>
        {/* front baffle */}
        <mesh position={[0, 0, d / 2 - 0.003]}>
          <planeGeometry args={[w - 0.05, h - 0.05]} />
          <meshStandardMaterial color="#3d3a32" metalness={0.3} roughness={0.7} transparent={virtual} opacity={opacity} />
        </mesh>
        {/* woofer: surround ring, cone, dust cap and a glow ring that follows level */}
        <group position={[0, lfe ? 0 : -0.1, front]}>
          <mesh>
            <torusGeometry args={[wooferR, 0.012, 12, 48]} />
            <meshStandardMaterial color="#8a8678" metalness={0.8} roughness={0.3} transparent={virtual} opacity={opacity} />
          </mesh>
          <mesh ref={cone} position={[0, 0, -0.005]}>
            <circleGeometry args={[wooferR - 0.012, 40]} />
            <meshStandardMaterial color="#0e0d0b" metalness={0.2} roughness={0.8} transparent={virtual} opacity={opacity} />
          </mesh>
          <mesh position={[0, 0, 0.006]}>
            <sphereGeometry args={[wooferR * 0.3, 20, 12, 0, Math.PI * 2, 0, Math.PI / 2]} />
            <meshStandardMaterial ref={cap} color="#1a1814" emissive={accent} emissiveIntensity={0.1} metalness={0.4} roughness={0.5} />
          </mesh>
          <mesh position={[0, 0, 0.002]}>
            <ringGeometry args={[wooferR + 0.016, wooferR + 0.03, 48]} />
            <meshBasicMaterial ref={glow} color={accent} transparent opacity={0.3} blending={THREE.AdditiveBlending} depthWrite={false} />
          </mesh>
        </group>
        {/* tweeter */}
        {!lfe && (
          <group position={[0, 0.22, front]}>
            <mesh><torusGeometry args={[0.04, 0.008, 10, 32]} /><meshStandardMaterial color="#8a8678" metalness={0.8} roughness={0.3} transparent={virtual} opacity={opacity} /></mesh>
            <mesh position={[0, 0, 0.004]}><sphereGeometry args={[0.03, 16, 10, 0, Math.PI * 2, 0, Math.PI / 2]} /><meshStandardMaterial color="#2c2923" metalness={0.6} roughness={0.35} transparent={virtual} opacity={opacity} /></mesh>
          </group>
        )}
        {/* overhead speakers hang from a short bracket and a faint plumb line marks their place on the floor */}
        {!lfe && info.position[1] > 2.2 && (
          <>
            <mesh position={[0, h / 2 + 0.12, -0.02]}>
              <cylinderGeometry args={[0.012, 0.012, 0.24, 8]} />
              <meshStandardMaterial color="#35322b" metalness={0.8} roughness={0.35} />
            </mesh>
            <mesh position={[0, -info.position[1] / 2, 0]}>
              <cylinderGeometry args={[0.0025, 0.0025, info.position[1], 6]} />
              <meshBasicMaterial color={C.signal} transparent opacity={0.22} depthWrite={false} />
            </mesh>
          </>
        )}
        {/* stand */}
        {!lfe && info.position[1] <= 2.2 && (
          <>
            <mesh position={[0, -h / 2 - (info.position[1] - h / 2) / 2, 0]}>
              <cylinderGeometry args={[0.018, 0.018, info.position[1] - h / 2, 12]} />
              <meshStandardMaterial color="#35322b" metalness={0.8} roughness={0.35} transparent={virtual} opacity={opacity} />
            </mesh>
            <mesh position={[0, -info.position[1] + 0.012, 0]}>
              <cylinderGeometry args={[0.15, 0.17, 0.024, 32]} />
              <meshStandardMaterial color="#26231e" metalness={0.7} roughness={0.4} transparent={virtual} opacity={opacity} />
            </mesh>
          </>
        )}
        {/* selection / hover outline */}
        {(selected || hover) && (
          <mesh>
            <boxGeometry args={[w + 0.05, h + 0.05, d + 0.05]} />
            <meshBasicMaterial color={selected ? C.signal : C.bone} wireframe transparent opacity={selected ? 0.9 : 0.45} />
          </mesh>
        )}
        {/* wavefronts leave the face */}
        {showWaves && <Wavefronts getLevel={() => shape.current} color={accent} />}

        {(showLabels || hover || selected) && (
          <Html portal={portal} position={lfe ? [w / 2 + 0.62, 0, 0] : [0, h / 2 + 0.22, 0]} center zIndexRange={[20, 0]} style={{ pointerEvents: "none" }}>
            <div className={`scene-label whitespace-nowrap border bg-ink/90 px-1.5 py-[2px] text-center leading-[1.3] ${selected ? "border-signal" : "border-rule-strong"}`}>
              <div className={`label-b num ${selected ? "!text-signal" : ""}`}>{custom ? `${name} \u00B7 Ch ${custom.output + 1}` : name}</div>
              <div className="scene-sub num text-[10.5px] text-bone-dim">
                {custom ? `${signedDeg(custom.azimuthDeg)} \u00B7 ${custom.distanceM.toFixed(1)} m` : virtual ? "virtual" : <LevelTag index={index} fallback="—" />}
              </div>
            </div>
          </Html>
        )}
        {selected && (
          <Html portal={portal} position={[0, h / 2 + 0.9, 0]} center zIndexRange={[40, 10]}>
            <SpeakerCard info={info} index={index} virtual={virtual} outputCh={custom?.output} onClose={onClose} />
          </Html>
        )}
      </group>

      {/* soft contact shadow on the floor under the stand */}
      <mesh position={[info.position[0], 0.004, info.position[2]]} rotation={[-Math.PI / 2, 0, 0]}>
        <circleGeometry args={[lfe ? 0.45 : 0.3, 32]} />
        <meshBasicMaterial color="#000000" transparent opacity={0.45} depthWrite={false} />
      </mesh>

      {showWaves && !lfe && <WaveStream from={origin} to={HEAD} getLevel={() => shape.current} color={C.signal} seed={index + 1} />}
    </>
  );
}
