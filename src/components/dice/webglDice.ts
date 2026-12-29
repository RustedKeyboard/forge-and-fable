import type { Die, RollOutcome } from '../../types/ipc';

export interface DiceInstanceSpec {
  die: Exclude<Die, 'd100'>;
  /** Displayed face index (0-based into faceLabels). */
  targetFaceIndex: number;
  /** Numeric value from rpg-core RollOutcome. */
  value: number;
  /** Whether this die was kept (true) or dropped in Advantage/Disadvantage (false). */
  kept: boolean;
  /** Optional custom face labels (used for d100 tens die: 00..90). */
  isTensDie?: boolean;
  highlight: 'normal' | 'crit' | 'fumble' | 'dropped';
}

type Vec3 = [number, number, number];
type Quat = [number, number, number, number]; // [x, y, z, w]

interface FaceOrientation {
  normal: Vec3;
  up: Vec3;
  right: Vec3;
}

interface PolyhedronMesh {
  positions: Float32Array;
  normals: Float32Array;
  uvs: Float32Array;
  vertexCount: number;
  faces: FaceOrientation[];
}

interface DieAnimState {
  spec: DiceInstanceSpec;
  meshKey: Exclude<Die, 'd100'>;
  startPos: [number, number];
  endPos: [number, number];
  spinAxis: Vec3;
  spinTotalRad: number;
  targetQuat: Quat;
  startDelay: number;
  duration: number;
  bouncesFired: number;
}

// ============================================================================
// Vector / Quaternion / Matrix Math
// ============================================================================

function sub3(a: Vec3, b: Vec3): Vec3 {
  return [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
}

function add3(a: Vec3, b: Vec3): Vec3 {
  return [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
}

function scale3(a: Vec3, s: number): Vec3 {
  return [a[0] * s, a[1] * s, a[2] * s];
}

function dot3(a: Vec3, b: Vec3): number {
  return a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
}

function cross3(a: Vec3, b: Vec3): Vec3 {
  return [
    a[1] * b[2] - a[2] * b[1],
    a[2] * b[0] - a[0] * b[2],
    a[0] * b[1] - a[1] * b[0],
  ];
}

function len3(a: Vec3): number {
  return Math.hypot(a[0], a[1], a[2]);
}

function norm3(a: Vec3): Vec3 {
  const l = len3(a) || 1;
  return [a[0] / l, a[1] / l, a[2] / l];
}

function quatFromAxisAngle(axis: Vec3, rad: number): Quat {
  const n = norm3(axis);
  const half = rad * 0.5;
  const s = Math.sin(half);
  return [n[0] * s, n[1] * s, n[2] * s, Math.cos(half)];
}

function quatMul(a: Quat, b: Quat): Quat {
  const [ax, ay, az, aw] = a;
  const [bx, by, bz, bw] = b;
  return [
    aw * bx + ax * bw + ay * bz - az * by,
    aw * by - ax * bz + ay * bw + az * bx,
    aw * bz + ax * by - ay * bx + az * bw,
    aw * bw - ax * bx - ay * by - az * bz,
  ];
}

function quatNormalize(q: Quat): Quat {
  const l = Math.hypot(q[0], q[1], q[2], q[3]) || 1;
  return [q[0] / l, q[1] / l, q[2] / l, q[3] / l];
}

function quatFromMat3(m: number[]): Quat {
  // m is row-major 3x3
  const trace = m[0] + m[4] + m[8];
  let x = 0;
  let y = 0;
  let z = 0;
  let w = 1;
  if (trace > 0) {
    const s = Math.sqrt(trace + 1.0) * 2;
    w = 0.25 * s;
    x = (m[7] - m[5]) / s;
    y = (m[2] - m[6]) / s;
    z = (m[3] - m[1]) / s;
  } else if (m[0] > m[4] && m[0] > m[8]) {
    const s = Math.sqrt(1.0 + m[0] - m[4] - m[8]) * 2;
    w = (m[7] - m[5]) / s;
    x = 0.25 * s;
    y = (m[1] + m[3]) / s;
    z = (m[2] + m[6]) / s;
  } else if (m[4] > m[8]) {
    const s = Math.sqrt(1.0 + m[4] - m[0] - m[8]) * 2;
    w = (m[2] - m[6]) / s;
    x = (m[1] + m[3]) / s;
    y = 0.25 * s;
    z = (m[5] + m[7]) / s;
  } else {
    const s = Math.sqrt(1.0 + m[8] - m[0] - m[4]) * 2;
    w = (m[3] - m[1]) / s;
    x = (m[2] + m[6]) / s;
    y = (m[5] + m[7]) / s;
    z = 0.25 * s;
  }
  return quatNormalize([x, y, z, w]);
}

/**
 * Exact closed-form rotation quaternion aligning face (right, up, normal)
 * so the face points cleanly toward the viewer camera with upright numeral.
 */
function targetQuatForFace(face: FaceOrientation): Quat {
  // Target basis in world space: slightly tilted toward top-down camera
  const tn: Vec3 = norm3([0, 0.22, 0.975]);
  const tu: Vec3 = norm3([0, 0.975, -0.22]);
  const tr: Vec3 = norm3(cross3(tu, tn));

  // R = [tr tu tn] * [fr fu fn]^T  (row-major 3x3)
  const fr = face.right;
  const fu = face.up;
  const fn = face.normal;
  const m = [
    tr[0] * fr[0] + tu[0] * fu[0] + tn[0] * fn[0],
    tr[0] * fr[1] + tu[0] * fu[1] + tn[0] * fn[1],
    tr[0] * fr[2] + tu[0] * fu[2] + tn[0] * fn[2],

    tr[1] * fr[0] + tu[1] * fu[0] + tn[1] * fn[0],
    tr[1] * fr[1] + tu[1] * fu[1] + tn[1] * fn[1],
    tr[1] * fr[2] + tu[1] * fu[2] + tn[1] * fn[2],

    tr[2] * fr[0] + tu[2] * fu[0] + tn[2] * fn[0],
    tr[2] * fr[1] + tu[2] * fu[1] + tn[2] * fn[1],
    tr[2] * fr[2] + tu[2] * fu[2] + tn[2] * fn[2],
  ];
  return quatFromMat3(m);
}

function mat4Perspective(fovRad: number, aspect: number, near: number, far: number): Float32Array {
  const f = 1.0 / Math.tan(fovRad / 2);
  const nf = 1 / (near - far);
  return new Float32Array([
    f / aspect, 0, 0, 0,
    0, f, 0, 0,
    0, 0, (far + near) * nf, -1,
    0, 0, 2 * far * near * nf, 0,
  ]);
}

function mat4Model(pos: Vec3, q: Quat, scale: number): Float32Array {
  const [x, y, z, w] = q;
  const x2 = x + x;
  const y2 = y + y;
  const z2 = z + z;
  const xx = x * x2;
  const xy = x * y2;
  const xz = x * z2;
  const yy = y * y2;
  const yz = y * z2;
  const zz = z * z2;
  const wx = w * x2;
  const wy = w * y2;
  const wz = w * z2;

  // Column-major 4x4 for WebGL
  return new Float32Array([
    (1 - (yy + zz)) * scale, (xy + wz) * scale, (xz - wy) * scale, 0,
    (xy - wz) * scale, (1 - (xx + zz)) * scale, (yz + wx) * scale, 0,
    (xz + wy) * scale, (yz - wx) * scale, (1 - (xx + yy)) * scale, 0,
    pos[0], pos[1], pos[2], 1,
  ]);
}

// ============================================================================
// Polyhedral Geometry Builders (d4, d6, d8, d10, d12, d20)
// ============================================================================

const ATLAS_COLS = 5;
const ATLAS_ROWS = 4;

function buildPolyhedronFromPolygons(polygons: Vec3[][], uvScale = 0.43): PolyhedronMesh {
  const posArr: number[] = [];
  const normArr: number[] = [];
  const uvArr: number[] = [];
  const faces: FaceOrientation[] = [];

  for (let fIdx = 0; fIdx < polygons.length; fIdx++) {
    const poly = polygons[fIdx];
    let center: Vec3 = [0, 0, 0];
    for (const v of poly) center = add3(center, v);
    center = scale3(center, 1 / poly.length);

    let normal = norm3(cross3(sub3(poly[1], poly[0]), sub3(poly[2], poly[0])));
    // Ensure outward normal
    if (dot3(normal, center) < 0) {
      normal = scale3(normal, -1);
      poly.reverse();
    }

    // Build orthonormal face tangent basis (right, up, normal)
    const rawUp = sub3(poly[0], center);
    const projUp = sub3(rawUp, scale3(normal, dot3(rawUp, normal)));
    const up = len3(projUp) > 1e-4 ? norm3(projUp) : norm3(cross3([1, 0, 0], normal));
    const right = norm3(cross3(up, normal));

    faces.push({ normal, up, right });

    // Compute max radius in face plane for normalized UV fitting
    let maxR = 0.001;
    for (const v of poly) {
      const d = sub3(v, center);
      const r = Math.hypot(dot3(d, right), dot3(d, up));
      if (r > maxR) maxR = r;
    }

    const col = fIdx % ATLAS_COLS;
    const row = Math.floor(fIdx / ATLAS_COLS);
    const u0 = col / ATLAS_COLS;
    const v0 = row / ATLAS_ROWS;
    const du = 1 / ATLAS_COLS;
    const dv = 1 / ATLAS_ROWS;

    const projectUv = (v: Vec3): [number, number] => {
      const d = sub3(v, center);
      const lx = (dot3(d, right) / maxR) * uvScale + 0.5;
      const ly = 0.5 - (dot3(d, up) / maxR) * uvScale;
      return [u0 + lx * du, v0 + ly * dv];
    };

    // Fan triangulation
    for (let i = 1; i < poly.length - 1; i++) {
      const tri = [poly[0], poly[i], poly[i + 1]];
      for (const v of tri) {
        posArr.push(v[0], v[1], v[2]);
        normArr.push(normal[0], normal[1], normal[2]);
        const [u, tv] = projectUv(v);
        uvArr.push(u, tv);
      }
    }
  }

  return {
    positions: new Float32Array(posArr),
    normals: new Float32Array(normArr),
    uvs: new Float32Array(uvArr),
    vertexCount: posArr.length / 3,
    faces,
  };
}

function createD4Mesh(): PolyhedronMesh {
  const v: Vec3[] = [
    norm3([1, 1, 1]),
    norm3([1, -1, -1]),
    norm3([-1, 1, -1]),
    norm3([-1, -1, 1]),
  ];
  return buildPolyhedronFromPolygons(
    [
      [v[0], v[1], v[2]],
      [v[0], v[3], v[1]],
      [v[0], v[2], v[3]],
      [v[1], v[3], v[2]],
    ],
    0.36,
  );
}

function createD6Mesh(): PolyhedronMesh {
  const s = 0.72;
  const p = (x: number, y: number, z: number): Vec3 => [x * s, y * s, z * s];
  // 6 faces ordered 1..6 (opposite faces sum to 7)
  return buildPolyhedronFromPolygons(
    [
      [p(-1, 1, 1), p(-1, -1, 1), p(1, -1, 1), p(1, 1, 1)], // 1 (+Z)
      [p(-1, 1, -1), p(-1, 1, 1), p(1, 1, 1), p(1, 1, -1)], // 2 (+Y)
      [p(1, 1, 1), p(1, -1, 1), p(1, -1, -1), p(1, 1, -1)], // 3 (+X)
      [p(-1, 1, -1), p(-1, -1, -1), p(-1, -1, 1), p(-1, 1, 1)], // 4 (-X)
      [p(-1, -1, 1), p(-1, -1, -1), p(1, -1, -1), p(1, -1, 1)], // 5 (-Y)
      [p(1, 1, -1), p(1, -1, -1), p(-1, -1, -1), p(-1, 1, -1)], // 6 (-Z)
    ],
    0.42,
  );
}

function createD8Mesh(): PolyhedronMesh {
  const top: Vec3 = [0, 1, 0];
  const bot: Vec3 = [0, -1, 0];
  const r: Vec3[] = [
    [1, 0, 0],
    [0, 0, 1],
    [-1, 0, 0],
    [0, 0, -1],
  ];
  return buildPolyhedronFromPolygons(
    [
      [top, r[0], r[1]],
      [top, r[1], r[2]],
      [top, r[2], r[3]],
      [top, r[3], r[0]],
      [bot, r[1], r[0]],
      [bot, r[2], r[1]],
      [bot, r[3], r[2]],
      [bot, r[0], r[3]],
    ],
    0.38,
  );
}

function createD10Mesh(): PolyhedronMesh {
  const top: Vec3 = [0, 0.96, 0];
  const bot: Vec3 = [0, -0.96, 0];
  const ringR = 0.92;
  const ringY = 0.11;
  const upper: Vec3[] = [];
  const lower: Vec3[] = [];
  for (let i = 0; i < 5; i++) {
    const a1 = (i * 2 * Math.PI) / 5;
    const a2 = a1 + Math.PI / 5;
    upper.push([Math.cos(a1) * ringR, ringY, Math.sin(a1) * ringR]);
    lower.push([Math.cos(a2) * ringR, -ringY, Math.sin(a2) * ringR]);
  }
  const polys: Vec3[][] = [];
  for (let i = 0; i < 5; i++) {
    const next = (i + 1) % 5;
    // Upper kite
    polys.push([top, upper[i], lower[i], upper[next]]);
  }
  for (let i = 0; i < 5; i++) {
    const prev = (i + 4) % 5;
    // Lower kite
    polys.push([bot, lower[i], upper[i], lower[prev]]);
  }
  return buildPolyhedronFromPolygons(polys, 0.36);
}

function icosahedronRaw(): { verts: Vec3[]; faces: [number, number, number][] } {
  const t = (1 + Math.sqrt(5)) / 2;
  const verts: Vec3[] = [
    [-1, t, 0], [1, t, 0], [-1, -t, 0], [1, -t, 0],
    [0, -1, t], [0, 1, t], [0, -1, -t], [0, 1, -t],
    [t, 0, -1], [t, 0, 1], [-t, 0, -1], [-t, 0, 1],
  ].map((v) => norm3(v as Vec3));

  const faces: [number, number, number][] = [
    [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11],
    [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
    [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9],
    [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
  ];
  return { verts, faces };
}

function createD20Mesh(): PolyhedronMesh {
  const { verts, faces } = icosahedronRaw();
  const polys = faces.map(([a, b, c]) => [verts[a], verts[b], verts[c]]);
  return buildPolyhedronFromPolygons(polys, 0.37);
}

function createD12Mesh(): PolyhedronMesh {
  // Dual of the regular icosahedron: 12 regular pentagon faces!
  const { verts: icoVerts, faces: icoFaces } = icosahedronRaw();
  const dodecaVerts: Vec3[] = icoFaces.map(([a, b, c]) =>
    norm3(scale3(add3(add3(icoVerts[a], icoVerts[b]), icoVerts[c]), 1 / 3)),
  );

  const polys: Vec3[][] = [];
  for (let i = 0; i < icoVerts.length; i++) {
    const faceNormal = icoVerts[i];
    const ring = icoFaces
      .map((f, idx) => (f.includes(i) ? dodecaVerts[idx] : null))
      .filter((v): v is Vec3 => v !== null);

    // Sort 5 pentagon vertices counter-clockwise around faceNormal
    const refAxis = norm3(sub3(ring[0], scale3(faceNormal, dot3(ring[0], faceNormal))));
    const bitangent = norm3(cross3(faceNormal, refAxis));
    ring.sort((a, b) => {
      const angA = Math.atan2(dot3(a, bitangent), dot3(a, refAxis));
      const angB = Math.atan2(dot3(b, bitangent), dot3(b, refAxis));
      return angA - angB;
    });
    polys.push(ring);
  }
  return buildPolyhedronFromPolygons(polys, 0.42);
}

// ============================================================================
// Procedural Dice Face Texture Atlas
// ============================================================================

function buildFaceAtlasCanvas(
  labels: string[],
  theme: 'obsidian' | 'tens',
): HTMLCanvasElement {
  const tileW = 192;
  const tileH = 192;
  const canvas = document.createElement('canvas');
  canvas.width = ATLAS_COLS * tileW;
  canvas.height = ATLAS_ROWS * tileH;
  const ctx = canvas.getContext('2d');
  if (!ctx) return canvas;

  for (let i = 0; i < ATLAS_COLS * ATLAS_ROWS; i++) {
    const col = i % ATLAS_COLS;
    const row = Math.floor(i / ATLAS_COLS);
    const x = col * tileW;
    const y = row * tileH;
    const label = labels[i] ?? '';

    // Rich radial metallic/obsidian facet fill
    const grad = ctx.createRadialGradient(
      x + tileW * 0.42,
      y + tileH * 0.36,
      12,
      x + tileW * 0.5,
      y + tileH * 0.5,
      tileW * 0.72,
    );
    if (theme === 'tens') {
      grad.addColorStop(0, '#362d47');
      grad.addColorStop(0.65, '#1e192a');
      grad.addColorStop(1, '#120f1a');
    } else {
      grad.addColorStop(0, '#2d2638');
      grad.addColorStop(0.62, '#181420');
      grad.addColorStop(1, '#0e0c14');
    }
    ctx.fillStyle = grad;
    ctx.fillRect(x, y, tileW, tileH);

    // Subtle inlaid bevel border
    ctx.strokeStyle = 'rgba(245, 158, 11, 0.28)';
    ctx.lineWidth = 4;
    ctx.strokeRect(x + 8, y + 8, tileW - 16, tileH - 16);

    if (!label) continue;

    // Numeral ink color (gold for 20 / 00, crimson for 1, ivory-gold for standard)
    const isTwenty = label === '20';
    const isOne = label === '1';
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.font = `700 ${label.length >= 2 ? 78 : 88}px Georgia, "Times New Roman", serif`;

    // Soft engraved shadow
    ctx.fillStyle = 'rgba(0, 0, 0, 0.65)';
    ctx.fillText(label, x + tileW / 2 + 2, y + tileH / 2 + 4);

    ctx.fillStyle = isTwenty ? '#fbbf24' : isOne ? '#f87171' : '#f5ebd6';
    ctx.fillText(label, x + tileW / 2, y + tileH / 2);

    // Underline dot under 6 and 9 for tabletop clarity
    if (label === '6' || label === '9') {
      ctx.beginPath();
      ctx.arc(x + tileW / 2, y + tileH / 2 + 48, 5, 0, Math.PI * 2);
      ctx.fillStyle = '#f59e0b';
      ctx.fill();
    }
  }

  return canvas;
}

// ============================================================================
// Parse rpg-core RollOutcome -> Exact 3D Dice Instances
// ============================================================================

export function parseDieFromExpr(expr: string): Die {
  const m = expr.toLowerCase().match(/d(100|20|12|10|8|6|4)\b/);
  if (!m) return 'd20';
  return `d${m[1]}` as Die;
}

export function buildDiceSpecsFromOutcome(outcome: RollOutcome): DiceInstanceSpec[] {
  const die = parseDieFromExpr(outcome.expr);
  const keptPool = [...outcome.kept];

  const takeKeptFlag = (val: number): boolean => {
    const idx = keptPool.indexOf(val);
    if (idx >= 0) {
      keptPool.splice(idx, 1);
      return true;
    }
    return false;
  };

  const specs: DiceInstanceSpec[] = [];

  if (die === 'd100') {
    for (const val of outcome.rolls.slice(0, 4)) {
      const kept = takeKeptFlag(val);
      const clamped = Math.max(1, Math.min(100, val));
      const tensIdx = clamped === 100 ? 0 : Math.floor(clamped / 10); // 0->00, 1->10..9->90
      const onesIdx = clamped % 10; // 0->0..9->9
      specs.push({
        die: 'd10',
        targetFaceIndex: tensIdx,
        value: tensIdx * 10,
        kept,
        isTensDie: true,
        highlight: !kept ? 'dropped' : clamped === 100 ? 'crit' : clamped === 1 ? 'fumble' : 'normal',
      });
      specs.push({
        die: 'd10',
        targetFaceIndex: onesIdx === 0 ? 9 : onesIdx - 1,
        value: onesIdx,
        kept,
        isTensDie: false,
        highlight: !kept ? 'dropped' : clamped === 100 ? 'crit' : clamped === 1 ? 'fumble' : 'normal',
      });
    }
    return specs;
  }

  const maxFaces = Number(die.slice(1));
  // Render up to 6 dice simultaneously for clean tray readability
  for (const val of outcome.rolls.slice(0, 6)) {
    const kept = takeKeptFlag(val);
    const faceIdx = Math.max(0, Math.min(maxFaces - 1, val - 1));
    let highlight: DiceInstanceSpec['highlight'] = 'normal';
    if (!kept) highlight = 'dropped';
    else if (die === 'd20' && val === 20) highlight = 'crit';
    else if (die === 'd20' && val === 1) highlight = 'fumble';

    specs.push({
      die,
      targetFaceIndex: faceIdx,
      value: val,
      kept,
      highlight,
    });
  }

  return specs;
}

// ============================================================================
// WebGL 3D Dice Renderer
// ============================================================================

const VERT_SRC = `
  attribute vec3 aPos;
  attribute vec3 aNormal;
  attribute vec2 aUv;

  uniform mat4 uProj;
  uniform mat4 uModel;

  varying vec3 vNormal;
  varying vec3 vWorldPos;
  varying vec2 vUv;

  void main() {
    vec4 world = uModel * vec4(aPos, 1.0);
    vWorldPos = world.xyz;
    vNormal = normalize(mat3(uModel) * aNormal);
    vUv = aUv;
    gl_Position = uProj * world;
  }
`;

const FRAG_SRC = `
  precision mediump float;

  uniform sampler2D uTex;
  uniform vec3 uTint;
  uniform float uRimBoost;
  uniform vec3 uRimColor;
  uniform float uDim;

  varying vec3 vNormal;
  varying vec3 vWorldPos;
  varying vec2 vUv;

  void main() {
    vec3 N = normalize(vNormal);
    vec3 L1 = normalize(vec3(0.45, 0.85, 0.95));
    vec3 L2 = normalize(vec3(-0.7, -0.3, 0.55));
    vec3 V = normalize(vec3(0.0, 0.4, 6.2) - vWorldPos);

    float diff1 = max(dot(N, L1), 0.0);
    float diff2 = max(dot(N, L2), 0.0) * 0.35;
    vec3 H = normalize(L1 + V);
    float spec = pow(max(dot(N, H), 0.0), 36.0) * 0.48;
    float fresnel = pow(1.0 - max(dot(N, V), 0.0), 2.6);

    vec3 base = texture2D(uTex, vUv).rgb * uTint;
    vec3 lit = base * (0.42 + diff1 * 0.72 + diff2) + vec3(1.0, 0.92, 0.75) * spec;
    lit += uRimColor * fresnel * uRimBoost;
    lit = mix(lit, vec3(0.18, 0.17, 0.22), uDim);

    gl_FragColor = vec4(lit, 1.0);
  }
`;

const TRAY_VERT_SRC = `
  attribute vec2 aPos;
  varying vec2 vPos;
  void main() {
    vPos = aPos;
    gl_Position = vec4(aPos, 0.98, 1.0);
  }
`;

const TRAY_FRAG_SRC = `
  precision mediump float;
  varying vec2 vPos;
  uniform float uFlash;
  uniform vec3 uFlashColor;

  void main() {
    // Rich dark emerald-obsidian velvet baize + oak frame border
    vec2 ap = abs(vPos);
    float edge = max(ap.x, ap.y);
    float dist = length(vPos * vec2(0.85, 1.1));

    vec3 feltCenter = vec3(0.08, 0.14, 0.13);
    vec3 feltEdge = vec3(0.035, 0.055, 0.065);
    vec3 color = mix(feltCenter, feltEdge, clamp(dist * 0.95, 0.0, 1.0));

    // Subtle fabric grain
    float grain = fract(sin(dot(vPos * 180.0, vec2(12.9898, 78.233))) * 43758.5453);
    color += (grain - 0.5) * 0.015;

    // Gold inlay hairline
    if (edge > 0.915 && edge < 0.935) {
      color = mix(color, vec3(0.75, 0.54, 0.2), 0.55);
    }
    // Mahogany/obsidian outer frame
    if (edge >= 0.935) {
      color = mix(vec3(0.14, 0.09, 0.06), vec3(0.07, 0.05, 0.04), (edge - 0.935) * 14.0);
    }

    // Crit / Fumble radial glow flash
    color += uFlashColor * uFlash * (1.0 - clamp(dist * 0.85, 0.0, 1.0)) * 0.45;
    gl_FragColor = vec4(color, 1.0);
  }
`;

interface GlMeshBuffers {
  pos: WebGLBuffer;
  norm: WebGLBuffer;
  uv: WebGLBuffer;
  vertexCount: number;
  faces: FaceOrientation[];
}

export class WebGlDiceRenderer {
  private canvas: HTMLCanvasElement;
  private gl: WebGLRenderingContext | null = null;
  private diceProgram: WebGLProgram | null = null;
  private trayProgram: WebGLProgram | null = null;
  private trayBuf: WebGLBuffer | null = null;
  private meshes: Partial<Record<Exclude<Die, 'd100'>, GlMeshBuffers>> = {};
  private standardTex: WebGLTexture | null = null;
  private tensTex: WebGLTexture | null = null;

  private activeDice: DieAnimState[] = [];
  private animStartMs = 0;
  private rafId: number | null = null;
  private settled = true;
  private flashStrength = 0;
  private flashColor: Vec3 = [1, 0.78, 0.2];
  private onBounce?: (intensity: number) => void;
  private onSettled?: () => void;

  public readonly isWebGlSupported: boolean;

  constructor(canvas: HTMLCanvasElement) {
    this.canvas = canvas;
    const gl =
      (canvas.getContext('webgl', { antialias: true, alpha: false }) as WebGLRenderingContext | null) ||
      (canvas.getContext('experimental-webgl', { antialias: true, alpha: false }) as WebGLRenderingContext | null);

    if (!gl) {
      this.isWebGlSupported = false;
      return;
    }

    this.gl = gl;
    this.isWebGlSupported = this.initGl(gl);
  }

  private compileShader(gl: WebGLRenderingContext, type: number, src: string): WebGLShader | null {
    const sh = gl.createShader(type);
    if (!sh) return null;
    gl.shaderSource(sh, src);
    gl.compileShader(sh);
    if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
      gl.deleteShader(sh);
      return null;
    }
    return sh;
  }

  private linkProgram(gl: WebGLRenderingContext, vsSrc: string, fsSrc: string): WebGLProgram | null {
    const vs = this.compileShader(gl, gl.VERTEX_SHADER, vsSrc);
    const fs = this.compileShader(gl, gl.FRAGMENT_SHADER, fsSrc);
    if (!vs || !fs) return null;
    const prog = gl.createProgram();
    if (!prog) return null;
    gl.attachShader(prog, vs);
    gl.attachShader(prog, fs);
    gl.linkProgram(prog);
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
      gl.deleteProgram(prog);
      return null;
    }
    return prog;
  }

  private uploadTexture(gl: WebGLRenderingContext, canvas: HTMLCanvasElement): WebGLTexture | null {
    const tex = gl.createTexture();
    if (!tex) return null;
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, canvas);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    return tex;
  }

  private uploadMesh(gl: WebGLRenderingContext, mesh: PolyhedronMesh): GlMeshBuffers | null {
    const pos = gl.createBuffer();
    const norm = gl.createBuffer();
    const uv = gl.createBuffer();
    if (!pos || !norm || !uv) return null;

    gl.bindBuffer(gl.ARRAY_BUFFER, pos);
    gl.bufferData(gl.ARRAY_BUFFER, mesh.positions, gl.STATIC_DRAW);
    gl.bindBuffer(gl.ARRAY_BUFFER, norm);
    gl.bufferData(gl.ARRAY_BUFFER, mesh.normals, gl.STATIC_DRAW);
    gl.bindBuffer(gl.ARRAY_BUFFER, uv);
    gl.bufferData(gl.ARRAY_BUFFER, mesh.uvs, gl.STATIC_DRAW);

    return { pos, norm, uv, vertexCount: mesh.vertexCount, faces: mesh.faces };
  }

  private initGl(gl: WebGLRenderingContext): boolean {
    this.diceProgram = this.linkProgram(gl, VERT_SRC, FRAG_SRC);
    this.trayProgram = this.linkProgram(gl, TRAY_VERT_SRC, TRAY_FRAG_SRC);
    if (!this.diceProgram || !this.trayProgram) return false;

    const trayBuf = gl.createBuffer();
    if (!trayBuf) return false;
    gl.bindBuffer(gl.ARRAY_BUFFER, trayBuf);
    gl.bufferData(
      gl.ARRAY_BUFFER,
      new Float32Array([-1, -1, 1, -1, -1, 1, -1, 1, 1, -1, 1, 1]),
      gl.STATIC_DRAW,
    );
    this.trayBuf = trayBuf;

    const builders: Record<Exclude<Die, 'd100'>, () => PolyhedronMesh> = {
      d4: createD4Mesh,
      d6: createD6Mesh,
      d8: createD8Mesh,
      d10: createD10Mesh,
      d12: createD12Mesh,
      d20: createD20Mesh,
    };
    for (const key of Object.keys(builders) as Exclude<Die, 'd100'>[]) {
      const uploaded = this.uploadMesh(gl, builders[key]());
      if (uploaded) this.meshes[key] = uploaded;
    }

    const stdLabels = Array.from({ length: 20 }, (_, i) => String(i + 1));
    const tensLabels = ['00', '10', '20', '30', '40', '50', '60', '70', '80', '90'];
    this.standardTex = this.uploadTexture(gl, buildFaceAtlasCanvas(stdLabels, 'obsidian'));
    this.tensTex = this.uploadTexture(gl, buildFaceAtlasCanvas(tensLabels, 'tens'));

    gl.enable(gl.DEPTH_TEST);
    gl.enable(gl.CULL_FACE);
    gl.cullFace(gl.BACK);
    return true;
  }

  public rollOutcome(
    outcome: RollOutcome,
    opts?: {
      instant?: boolean;
      onBounce?: (intensity: number) => void;
      onSettled?: () => void;
    },
  ) {
    const specs = buildDiceSpecsFromOutcome(outcome);
    this.onBounce = opts?.onBounce;
    this.onSettled = opts?.onSettled;

    const count = specs.length;
    const spacing = count <= 2 ? 1.75 : count <= 4 ? 1.38 : 1.08;
    const startX = -((count - 1) * spacing) / 2;

    this.activeDice = specs.map((spec, idx) => {
      const mesh = this.meshes[spec.die];
      const faceIdx = mesh
        ? Math.max(0, Math.min(mesh.faces.length - 1, spec.targetFaceIndex))
        : 0;
      const targetQuat = mesh ? targetQuatForFace(mesh.faces[faceIdx]) : ([0, 0, 0, 1] as Quat);
      const endX = startX + idx * spacing;
      const endY = count > 4 ? (idx % 2 === 0 ? 0.25 : -0.25) : 0;

      return {
        spec,
        meshKey: spec.die,
        startPos: [endX - 2.6 - idx * 0.35, endY + (idx % 2 === 0 ? 1.2 : -1.1)],
        endPos: [endX, endY],
        spinAxis: norm3([
          0.6 + ((idx * 37) % 10) * 0.08,
          0.85 - ((idx * 19) % 7) * 0.1,
          0.45 + ((idx * 23) % 5) * 0.09,
        ]),
        spinTotalRad: Math.PI * (6 + (idx % 3) * 2),
        targetQuat,
        startDelay: idx * 55,
        duration: opts?.instant ? 1 : 1020 + idx * 70,
        bouncesFired: 0,
      };
    });

    this.flashStrength = 0;
    if (outcome.is_nat_20) {
      this.flashColor = [0.98, 0.76, 0.2];
    } else if (outcome.is_nat_1) {
      this.flashColor = [0.9, 0.22, 0.22];
    } else {
      this.flashColor = [0.65, 0.72, 0.85];
    }

    this.animStartMs = performance.now();
    this.settled = false;
    this.startLoop();
  }

  public skipToRest() {
    if (this.settled) return;
    this.animStartMs = performance.now() - 5000;
    this.renderFrame(performance.now());
  }

  public renderIdle() {
    if (this.activeDice.length === 0) {
      // Show an idle d20 resting on 20 before the first roll
      const mesh = this.meshes.d20;
      if (mesh) {
        this.activeDice = [
          {
            spec: {
              die: 'd20',
              targetFaceIndex: 19,
              value: 20,
              kept: true,
              highlight: 'normal',
            },
            meshKey: 'd20',
            startPos: [0, 0],
            endPos: [0, 0],
            spinAxis: [0, 1, 0],
            spinTotalRad: 0,
            targetQuat: targetQuatForFace(mesh.faces[19]),
            startDelay: 0,
            duration: 1,
            bouncesFired: 3,
          },
        ];
      }
    }
    this.renderFrame(performance.now());
  }

  private startLoop() {
    if (this.rafId !== null) cancelAnimationFrame(this.rafId);
    const tick = (now: number) => {
      const stillRunning = this.renderFrame(now);
      if (stillRunning) {
        this.rafId = requestAnimationFrame(tick);
      } else {
        this.rafId = null;
      }
    };
    this.rafId = requestAnimationFrame(tick);
  }

  private resizeIfNeeded() {
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.max(1, Math.floor(this.canvas.clientWidth * dpr));
    const h = Math.max(1, Math.floor(this.canvas.clientHeight * dpr));
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
    }
  }

  private renderFrame(now: number): boolean {
    const gl = this.gl;
    if (!gl || !this.diceProgram || !this.trayProgram || !this.trayBuf) return false;

    this.resizeIfNeeded();
    gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    gl.clearColor(0.05, 0.05, 0.07, 1);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);

    const elapsed = now - this.animStartMs;
    let anyMoving = false;

    for (const d of this.activeDice) {
      const localT = Math.max(0, Math.min(1, (elapsed - d.startDelay) / d.duration));
      if (localT < 1) anyMoving = true;

      // Trigger synchronized audio bounce foley ticks at impact points
      if (d.duration > 10) {
        if (localT >= 0.36 && d.bouncesFired < 1) {
          d.bouncesFired = 1;
          this.onBounce?.(0.85);
        } else if (localT >= 0.68 && d.bouncesFired < 2) {
          d.bouncesFired = 2;
          this.onBounce?.(0.5);
        } else if (localT >= 0.9 && d.bouncesFired < 3) {
          d.bouncesFired = 3;
          this.onBounce?.(0.25);
        }
      }
    }

    if (!anyMoving && !this.settled) {
      this.settled = true;
      this.flashStrength = 1.0;
      this.onSettled?.();
    } else if (this.flashStrength > 0.01) {
      this.flashStrength *= 0.92;
    } else {
      this.flashStrength = 0;
    }

    // 1. Draw Felt Dice Tray Background
    gl.disable(gl.DEPTH_TEST);
    gl.useProgram(this.trayProgram);
    const trayPosLoc = gl.getAttribLocation(this.trayProgram, 'aPos');
    gl.bindBuffer(gl.ARRAY_BUFFER, this.trayBuf);
    gl.enableVertexAttribArray(trayPosLoc);
    gl.vertexAttribPointer(trayPosLoc, 2, gl.FLOAT, false, 0, 0);
    gl.uniform1f(gl.getUniformLocation(this.trayProgram, 'uFlash'), this.flashStrength);
    gl.uniform3fv(gl.getUniformLocation(this.trayProgram, 'uFlashColor'), this.flashColor);
    gl.drawArrays(gl.TRIANGLES, 0, 6);
    gl.enable(gl.DEPTH_TEST);

    // 2. Draw 3D Polyhedral Dice
    const aspect = this.canvas.width / Math.max(1, this.canvas.height);
    const proj = mat4Perspective((34 * Math.PI) / 180, aspect, 0.1, 30);

    gl.useProgram(this.diceProgram);
    const aPos = gl.getAttribLocation(this.diceProgram, 'aPos');
    const aNorm = gl.getAttribLocation(this.diceProgram, 'aNormal');
    const aUv = gl.getAttribLocation(this.diceProgram, 'aUv');
    const uProj = gl.getUniformLocation(this.diceProgram, 'uProj');
    const uModel = gl.getUniformLocation(this.diceProgram, 'uModel');
    const uTex = gl.getUniformLocation(this.diceProgram, 'uTex');
    const uTint = gl.getUniformLocation(this.diceProgram, 'uTint');
    const uRimBoost = gl.getUniformLocation(this.diceProgram, 'uRimBoost');
    const uRimColor = gl.getUniformLocation(this.diceProgram, 'uRimColor');
    const uDim = gl.getUniformLocation(this.diceProgram, 'uDim');

    gl.uniformMatrix4fv(uProj, false, proj);
    gl.uniform1i(uTex, 0);

    const dieCount = Math.max(1, this.activeDice.length);
    const baseScale = dieCount <= 2 ? 0.68 : dieCount <= 4 ? 0.56 : 0.46;

    for (const d of this.activeDice) {
      const mesh = this.meshes[d.meshKey];
      if (!mesh) continue;

      const t = Math.max(0, Math.min(1, (elapsed - d.startDelay) / d.duration));
      // Smooth cubic deceleration for XY travel
      const travel = 1 - Math.pow(1 - t, 3);
      const px = d.startPos[0] + (d.endPos[0] - d.startPos[0]) * travel;
      const py = d.startPos[1] + (d.endPos[1] - d.startPos[1]) * travel;

      // Damped multi-bounce lift toward camera (+Z)
      const bounceLift =
        t < 1 ? Math.abs(Math.sin(t * Math.PI * 3)) * Math.pow(1 - t, 1.45) * 1.45 : 0;
      const pz = -5.8 + bounceLift;

      // Spin decelerates smoothly to EXACT targetQuat at t = 1!
      const remAngle = d.spinTotalRad * Math.pow(1 - t, 2.35);
      const spinQ = quatFromAxisAngle(d.spinAxis, remAngle);
      const rotQ = quatNormalize(quatMul(spinQ, d.targetQuat));

      const model = mat4Model([px, py, pz], rotQ, baseScale);
      gl.uniformMatrix4fv(uModel, false, model);

      // Highlight tint & Fresnel rim
      let tint: Vec3 = [1.0, 0.98, 0.95];
      let rimColor: Vec3 = [0.96, 0.68, 0.22];
      let rimBoost = 0.32;
      let dim = 0.0;

      if (d.spec.highlight === 'crit' && t >= 0.95) {
        tint = [1.18, 1.05, 0.78];
        rimColor = [1.0, 0.82, 0.25];
        rimBoost = 1.05;
      } else if (d.spec.highlight === 'fumble' && t >= 0.95) {
        tint = [1.05, 0.78, 0.78];
        rimColor = [0.95, 0.22, 0.22];
        rimBoost = 0.95;
      } else if (d.spec.highlight === 'dropped') {
        tint = [0.75, 0.76, 0.82];
        rimColor = [0.45, 0.5, 0.6];
        rimBoost = 0.15;
        dim = 0.55;
      }

      gl.uniform3fv(uTint, tint);
      gl.uniform3fv(uRimColor, rimColor);
      gl.uniform1f(uRimBoost, rimBoost);
      gl.uniform1f(uDim, dim);

      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, d.spec.isTensDie ? this.tensTex : this.standardTex);

      gl.bindBuffer(gl.ARRAY_BUFFER, mesh.pos);
      gl.enableVertexAttribArray(aPos);
      gl.vertexAttribPointer(aPos, 3, gl.FLOAT, false, 0, 0);

      gl.bindBuffer(gl.ARRAY_BUFFER, mesh.norm);
      gl.enableVertexAttribArray(aNorm);
      gl.vertexAttribPointer(aNorm, 3, gl.FLOAT, false, 0, 0);

      gl.bindBuffer(gl.ARRAY_BUFFER, mesh.uv);
      gl.enableVertexAttribArray(aUv);
      gl.vertexAttribPointer(aUv, 2, gl.FLOAT, false, 0, 0);

      gl.drawArrays(gl.TRIANGLES, 0, mesh.vertexCount);
    }

    return anyMoving || this.flashStrength > 0.02;
  }

  public dispose() {
    if (this.rafId !== null) {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
    const gl = this.gl;
    if (!gl) return;
    if (this.trayBuf) gl.deleteBuffer(this.trayBuf);
    if (this.standardTex) gl.deleteTexture(this.standardTex);
    if (this.tensTex) gl.deleteTexture(this.tensTex);
    for (const m of Object.values(this.meshes)) {
      if (!m) continue;
      gl.deleteBuffer(m.pos);
      gl.deleteBuffer(m.norm);
      gl.deleteBuffer(m.uv);
    }
    if (this.diceProgram) gl.deleteProgram(this.diceProgram);
    if (this.trayProgram) gl.deleteProgram(this.trayProgram);
    this.gl = null;
  }
}
