// Sound waves in the listening field. A stream is a flow of particles from a source to the listener's
// head, denser and brighter with the channel's real level. Wavefronts are rings that leave a speaker's
// face. Both are driven by engine telemetry (the per-channel peaks); with nothing playing they are dark.

import { useFrame, useThree } from "@react-three/fiber";
import { useMemo, useRef } from "react";
import { useDispose } from "./dispose";
import * as THREE from "three";

const VERTEX = /* glsl */ `
  uniform vec3 uFrom;
  uniform vec3 uTo;
  uniform float uTime;
  uniform float uLevel;
  uniform float uScale;
  attribute float aT;
  attribute float aSeed;
  varying float vAlpha;
  void main() {
    float speed = 0.16 + 0.34 * uLevel;
    float t = fract(aT + uTime * speed);
    vec3 dir = normalize(uTo - uFrom);
    vec3 side = normalize(cross(dir, vec3(0.0, 1.0, 0.0)) + vec3(0.0001, 0.0, 0.0));
    vec3 up = cross(side, dir);
    float ang = aSeed * 6.2831 + t * 7.0;
    float spread = sin(t * 3.14159) * (0.03 + 0.17 * uLevel) * (0.35 + aSeed);
    vec3 p = mix(uFrom, uTo, t) + (side * cos(ang) + up * sin(ang)) * spread;
    vAlpha = sin(t * 3.14159) * uLevel;
    vec4 mv = viewMatrix * vec4(p, 1.0);
    gl_PointSize = min((0.02 + 0.03 * uLevel) * uScale / -mv.z, 16.0);
    gl_Position = projectionMatrix * mv;
  }
`;

const FRAGMENT = /* glsl */ `
  uniform vec3 uColor;
  varying float vAlpha;
  void main() {
    vec2 c = gl_PointCoord - 0.5;
    float r = length(c) * 2.0;
    if (r > 1.0 || vAlpha < 0.01) discard;
    float soft = 1.0 - r * r;
    gl_FragColor = vec4(uColor, soft * vAlpha * 0.95);
  }
`;

const PARTICLES = 44;

/**
 * Particles flowing from `from` to `to`. `from` may be a ref to a moving object (the orbit source).
 * `getLevel` returns 0..1 each frame.
 */
export function WaveStream({
  from, to, getLevel, color, seed = 1,
}: {
  from: THREE.Vector3 | { current: THREE.Vector3 };
  to: THREE.Vector3;
  getLevel: () => number;
  color: string;
  seed?: number;
}) {
  const { size, camera, gl } = useThree();
  const mat = useRef<THREE.ShaderMaterial>(null);
  const smooth = useRef(0);
  const geometry = useMemo(() => {
    const g = new THREE.BufferGeometry();
    const t = new Float32Array(PARTICLES);
    const s = new Float32Array(PARTICLES);
    for (let i = 0; i < PARTICLES; i++) {
      t[i] = (i + ((i * 7 + seed * 13) % 10) / 10) / PARTICLES;
      s[i] = ((i * 0.618 + seed * 0.37) % 1);
    }
    g.setAttribute("position", new THREE.BufferAttribute(new Float32Array(PARTICLES * 3), 3));
    g.setAttribute("aT", new THREE.BufferAttribute(t, 1));
    g.setAttribute("aSeed", new THREE.BufferAttribute(s, 1));
    return g;
  }, [seed]);
  useDispose(geometry);
  const uniforms = useMemo(
    () => ({
      uFrom: { value: new THREE.Vector3() }, uTo: { value: new THREE.Vector3() }, uTime: { value: 0 },
      uLevel: { value: 0 }, uScale: { value: 600 }, uColor: { value: new THREE.Color(color) },
    }),
    [color],
  );

  useFrame((state, dt) => {
    if (!mat.current) return;
    const target = getLevel();
    smooth.current = target > smooth.current ? target : Math.max(target, smooth.current - dt * 1.5);
    const u = mat.current.uniforms;
    u.uTime.value = state.clock.elapsedTime;
    u.uLevel.value = smooth.current;
    u.uFrom.value.copy("current" in from ? from.current : from);
    u.uTo.value.copy(to);
    const fov = THREE.MathUtils.degToRad((camera as THREE.PerspectiveCamera).fov);
    u.uScale.value = (size.height * gl.getPixelRatio()) / (2 * Math.tan(fov / 2));
  });

  return (
    <points geometry={geometry} frustumCulled={false}>
      <shaderMaterial
        ref={mat} uniforms={uniforms} vertexShader={VERTEX} fragmentShader={FRAGMENT}
        transparent depthWrite={false} blending={THREE.AdditiveBlending}
      />
    </points>
  );
}

const RINGS = 3;

/** Rings that leave the speaker face and widen as they travel. Local +z is the speaker's front. */
export function Wavefronts({ getLevel, color }: { getLevel: () => number; color: string }) {
  const rings = useRef<(THREE.Mesh | null)[]>([]);
  const smooth = useRef(0);
  const geometry = useMemo(() => new THREE.RingGeometry(0.17, 0.185, 64), []);
  useDispose(geometry);

  useFrame((state, dt) => {
    const target = getLevel();
    smooth.current = target > smooth.current ? target : Math.max(target, smooth.current - dt * 1.5);
    const level = smooth.current;
    const t = state.clock.elapsedTime;
    for (let i = 0; i < RINGS; i++) {
      const m = rings.current[i];
      if (!m) continue;
      const phase = (t * (0.45 + level * 0.5) + i / RINGS) % 1;
      m.position.z = 0.22 + phase * 1.5;
      m.scale.setScalar(1 + phase * 2.4);
      const mm = m.material as THREE.MeshBasicMaterial;
      mm.opacity = level > 0.02 ? (1 - phase) * (1 - phase) * level * 0.8 : 0;
      m.visible = mm.opacity > 0.004;
    }
  });

  return (
    <group>
      {Array.from({ length: RINGS }, (_, i) => (
        <mesh key={i} ref={(m) => { rings.current[i] = m; }} geometry={geometry}>
          <meshBasicMaterial color={color} transparent opacity={0} side={THREE.DoubleSide} depthWrite={false} blending={THREE.AdditiveBlending} />
        </mesh>
      ))}
    </group>
  );
}
