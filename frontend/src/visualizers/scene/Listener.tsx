// The listener: a head and neck drawn as fine contour lines with a drifting scan glow, floating at ear
// height over a faint projector column. The ears light with the real left and right output level.
// Stylised and scaled up for visibility (not to scale). Visual only: it draws engine telemetry.

import { useFrame, useThree } from "@react-three/fiber";
import { Html } from "@react-three/drei";
import { useEffect, useMemo, useRef, useState } from "react";
import { useDispose } from "./dispose";
import * as THREE from "three";
import { headIfReady, loadHead } from "../../lib/headCache";
import type { HeadModel } from "../../lib/headModel";
import { C } from "../../lib/colors";
import { EAR_HEIGHT_M, levelFromDb } from "../../lib/sceneGeometry";
import { store } from "../../lib/store";
import { useOverlay } from "./overlay";

/** How much larger than life the head is drawn. */
export const HEAD_SCALE = 3;
// The app's own palette: bone-white contours, a vermilion scan band, teal ears.
const BONE = C.bone;
const HOT = C.signal;

const LINE_VERTEX = /* glsl */ `
  uniform float uScan;
  uniform float uTime;
  uniform float uBottom;
  attribute float aSeed;
  varying float vGlow;
  varying float vFade;
  varying float vFace;
  void main() {
    float y = position.y;
    vec3 n = normalize(vec3(position.x, 0.0, position.z - 0.012));
    vec3 worldPos = (modelMatrix * vec4(position, 1.0)).xyz;
    vec3 worldN = normalize(mat3(modelMatrix) * n);
    vFace = smoothstep(-0.25, 0.55, dot(worldN, normalize(cameraPosition - worldPos)));
    vGlow = smoothstep(0.02, 0.0, abs(y - uScan));
    vFade = smoothstep(uBottom, uBottom + 0.07, y);
    gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
  }
`;
const LINE_FRAGMENT = /* glsl */ `
  uniform vec3 uColor;
  uniform vec3 uHot;
  uniform float uPulse;
  varying float vGlow;
  varying float vFade;
  varying float vFace;
  void main() {
    vec3 col = mix(uColor, uHot, vGlow);
    float a = (0.46 + 0.5 * vGlow + 0.14 * uPulse) * (0.7 + 0.3 * vFace) * vFade;
    gl_FragColor = vec4(col, a);
  }
`;

const DUST_VERTEX = /* glsl */ `
  uniform float uScan;
  uniform float uTime;
  uniform float uScale;
  uniform float uPulse;
  uniform float uBottom;
  attribute float aSeed;
  varying float vGlow;
  varying float vFade;
  varying float vTw;
  varying float vFace;
  void main() {
    float y = position.y;
    vec3 n = normalize(vec3(position.x, 0.0, position.z - 0.012));
    vec3 worldPos = (modelMatrix * vec4(position, 1.0)).xyz;
    vec3 worldN = normalize(mat3(modelMatrix) * n);
    vFace = smoothstep(-0.25, 0.55, dot(worldN, normalize(cameraPosition - worldPos)));
    vGlow = smoothstep(0.03, 0.0, abs(y - uScan));
    vFade = smoothstep(uBottom, uBottom + 0.07, y);
    vTw = 0.55 + 0.45 * sin(uTime * (1.5 + aSeed * 2.0) + aSeed * 40.0);
    vec4 mv = modelViewMatrix * vec4(position, 1.0);
    float world = (0.0011 + aSeed * 0.001 + vGlow * 0.002 + uPulse * 0.0007) * ${HEAD_SCALE.toFixed(1)};
    gl_PointSize = world * uScale / -mv.z;
    gl_Position = projectionMatrix * mv;
  }
`;
const DUST_FRAGMENT = /* glsl */ `
  uniform vec3 uColor;
  uniform vec3 uHot;
  varying float vGlow;
  varying float vFade;
  varying float vTw;
  varying float vFace;
  void main() {
    vec2 c = gl_PointCoord - 0.5;
    float r = length(c) * 2.0;
    if (r > 1.0) discard;
    float soft = 1.0 - r * r;
    vec3 col = mix(uColor, uHot, vGlow);
    gl_FragColor = vec4(col, soft * (0.14 + 0.5 * vGlow) * (0.6 + 0.4 * vTw) * vFade);
  }
`;

const EAR_IDLE = new THREE.Color(C.mute);
const EAR_LIT = new THREE.Color(C.oxide);

/** Loads the head scan once, then draws it. While it loads (or if it cannot load) only the stand shows. */
export function Listener({ headphones }: { headphones: boolean }) {
  const portal = useOverlay();
  // Already loaded at app start in the usual case, so the head is there from the first frame.
  const [head, setHead] = useState<HeadModel | null>(() => headIfReady());
  const [failed, setFailed] = useState<string | null>(null);

  useEffect(() => {
    if (head) return;
    let live = true;
    loadHead()
      .then((m) => live && setHead(m))
      .catch((e: unknown) => live && setFailed(e instanceof Error ? e.message : String(e)));
    return () => { live = false; };
  }, [head]);

  return (
    <group>
      {head && <HeadFigure head={head} headphones={headphones} />}

      {/* projector column from the floor up to the neck */}
      <mesh position={[0, (EAR_HEIGHT_M + (head?.bottom ?? -0.15) * HEAD_SCALE) / 2, 0.02]}>
        <cylinderGeometry args={[0.09, 0.09, EAR_HEIGHT_M + (head?.bottom ?? -0.15) * HEAD_SCALE, 24, 1, true]} />
        <meshBasicMaterial color={C.boneDim} transparent opacity={0.03} side={THREE.DoubleSide} depthWrite={false} blending={THREE.AdditiveBlending} />
      </mesh>
      <mesh rotation={[-Math.PI / 2, 0, 0]} position={[0, 0.012, 0.02]}>
        <ringGeometry args={[0.11, 0.13, 48]} />
        <meshBasicMaterial color={C.boneDim} transparent opacity={0.45} depthWrite={false} blending={THREE.AdditiveBlending} />
      </mesh>

      <Html portal={portal} position={[0, 0.02, 0.6]} center style={{ pointerEvents: "none" }}>
        <span className="label whitespace-nowrap">{failed ? `Head model not loaded: ${failed}` : head ? "Listener" : "Loading head\u2026"}</span>
      </Html>
    </group>
  );
}

function HeadFigure({ head, headphones }: { head: HeadModel; headphones: boolean }) {
  const { size, camera, gl } = useThree();
  const lineMat = useRef<THREE.ShaderMaterial>(null);
  const dustMat = useRef<THREE.ShaderMaterial>(null);
  const earL = useRef<THREE.Mesh>(null);
  const earR = useRef<THREE.Mesh>(null);
  const smooth = useRef({ l: 0, r: 0, pulse: 0 });

  const lineGeo = useMemo(() => {
    const g = new THREE.BufferGeometry();
    g.setAttribute("position", new THREE.BufferAttribute(head.segments, 3));
    return g;
  }, [head]);
  const dustGeo = useMemo(() => {
    const g = new THREE.BufferGeometry();
    g.setAttribute("position", new THREE.BufferAttribute(head.dust, 3));
    const seeds = new Float32Array(head.dust.length / 3);
    for (let i = 0; i < seeds.length; i++) seeds[i] = (i * 0.6180339887) % 1;
    g.setAttribute("aSeed", new THREE.BufferAttribute(seeds, 1));
    return g;
  }, [head]);
  useDispose(lineGeo, dustGeo);

  const lineUniforms = useMemo(
    () => ({ uScan: { value: 0 }, uTime: { value: 0 }, uPulse: { value: 0 }, uBottom: { value: head.bottom }, uColor: { value: new THREE.Color(BONE) }, uHot: { value: new THREE.Color(HOT) } }),
    [head],
  );
  const dustUniforms = useMemo(
    () => ({ uScan: { value: 0 }, uTime: { value: 0 }, uScale: { value: 600 }, uPulse: { value: 0 }, uBottom: { value: head.bottom }, uColor: { value: new THREE.Color(BONE) }, uHot: { value: new THREE.Color(HOT) } }),
    [head],
  );

  useFrame((state, dt) => {
    const t = state.clock.elapsedTime;
    const s = store.get().status;
    const playing = s?.state === "playing";
    const lDb = playing ? (s?.peaksDb[0] ?? -120) : -120;
    const rDb = playing ? (s?.peaksDb[1] ?? lDb) : -120;
    const sm = smooth.current;
    const follow = (cur: number, target: number) => (target > cur ? target : Math.max(target, cur - dt * 1.6));
    sm.l = follow(sm.l, levelFromDb(lDb));
    sm.r = follow(sm.r, levelFromDb(rDb));
    sm.pulse = follow(sm.pulse, Math.max(sm.l, sm.r));

    // the scan band drifts from the crown down the neck and back
    const scan = -10; // no sweeping highlight: the head is a steady reference
    for (const m of [lineMat.current, dustMat.current]) {
      if (!m) continue;
      m.uniforms.uScan.value = scan;
      m.uniforms.uTime.value = t;
      m.uniforms.uPulse.value = sm.pulse;
    }
    if (dustMat.current) {
      const fov = THREE.MathUtils.degToRad((camera as THREE.PerspectiveCamera).fov);
      dustMat.current.uniforms.uScale.value = (size.height * gl.getPixelRatio()) / (2 * Math.tan(fov / 2));
    }
    const lit = (m: THREE.Mesh | null, level: number) => {
      if (!m) return;
      const mm = m.material as THREE.MeshBasicMaterial;
      mm.color.copy(EAR_IDLE).lerp(EAR_LIT, headphones ? 0.3 + level * 0.7 : level * 0.55);
      m.scale.setScalar(1 + level * 0.9);
    };
    lit(earL.current, sm.l);
    lit(earR.current, sm.r);
  });

  const occluder = useMemo(() => {
    const g = new THREE.BufferGeometry();
    g.setAttribute("position", new THREE.BufferAttribute(head.mesh.positions, 3));
    g.setIndex(new THREE.BufferAttribute(head.mesh.indices, 1));
    return g;
  }, [head]);
  useDispose(occluder);

  const f = head.features;
  return (
    <group position={[0, EAR_HEIGHT_M, 0]} scale={HEAD_SCALE}>
      {/* Invisible: writes depth only, so lines and points behind or inside the surface are hidden and
          only the outer skin of the scan shows. Pushed back a little so the contours on it stay clean. */}
      <mesh geometry={occluder} renderOrder={-10} frustumCulled={false}>
        <meshBasicMaterial colorWrite={false} polygonOffset polygonOffsetFactor={2} polygonOffsetUnits={2} />
      </mesh>
      <lineSegments geometry={lineGeo} frustumCulled={false}>
        <shaderMaterial
          ref={lineMat} uniforms={lineUniforms} vertexShader={LINE_VERTEX} fragmentShader={LINE_FRAGMENT}
          transparent depthWrite={false} depthTest
        />
      </lineSegments>
      <points geometry={dustGeo} frustumCulled={false}>
        <shaderMaterial
          ref={dustMat} uniforms={dustUniforms} vertexShader={DUST_VERTEX} fragmentShader={DUST_FRAGMENT}
          transparent depthWrite={false} depthTest
        />
      </points>
      {/* ears: glow with the real left / right output level */}
      <mesh ref={earL} position={f.ears.left}>
        <sphereGeometry args={[0.004, 14, 14]} />
        <meshBasicMaterial color={EAR_IDLE} />
      </mesh>
      <mesh ref={earR} position={f.ears.right}>
        <sphereGeometry args={[0.004, 14, 14]} />
        <meshBasicMaterial color={EAR_IDLE} />
      </mesh>
      {/* gaze: a faint line from the nose toward the front speakers */}
      <mesh position={[0, f.nose[1], f.nose[2] - 0.35]} rotation={[Math.PI / 2, 0, 0]}>
        <cylinderGeometry args={[0.0012, 0.0012, 0.7, 6]} />
        <meshBasicMaterial color={C.boneDim} transparent opacity={0.28} depthWrite={false} blending={THREE.AdditiveBlending} />
      </mesh>
    </group>
  );
}
