'use strict';
// Build rigid, bind-space GLBs from the converter's temporary donor files.
// No preview animations or game files are distributed with this script.
const fs = require('node:fs'),
  path = require('node:path'),
  zlib = require('node:zlib');
const dir = process.argv[2];
if (!dir) throw Error('Usage: node generate.cjs INPUT_DIRECTORY');
const readJson = (name) => JSON.parse(fs.readFileSync(path.join(dir, name + '.json'), 'utf8'));
const rig = readJson('rig');
function donor(name) {
  const data = readJson(name);
  data.tex = fs.readFileSync(path.join(dir, name + '.rgba'));
  if (data.tex.length !== 4 * data.w * data.h) throw Error('Invalid texture ' + name);
  return data;
}
function u32(n) {
  let b = Buffer.alloc(4);
  b.writeUInt32BE(n >>> 0);
  return b;
}
const crc = new Uint32Array(256).map((_, k) => {
  for (let i = 0; i < 8; i++) k = (k >>> 1) ^ (k & 1 ? 0xedb88320 : 0);
  return k;
});
function chunk(t, d) {
  d = Buffer.concat([Buffer.from(t), d]);
  let x = -1;
  for (let c of d) x = (x >>> 8) ^ crc[(x ^ c) & 255];
  return Buffer.concat([u32(d.length - 4), d, u32(x ^ -1)]);
}
function png(b, w, h) {
  let size = w * 4 + 1,
    rows = Buffer.alloc(size * h);
  for (let i = 0; i < h; i++) b.copy(rows, i * size + 1, i * w * 4, (i + 1) * w * 4);
  return Buffer.concat([
    Buffer.from('89504e470d0a1a0a', 'hex'),
    chunk('IHDR', Buffer.concat([u32(w), u32(h), Buffer.from([8, 6, 0, 0, 0])])),
    chunk('IDAT', zlib.deflateSync(rows, { level: 7 })),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}
const mul = (a, k) => a.map((q) => q * k),
  add = (a, b) => a.map((q, i) => q + b[i]),
  sub = (a, b) => add(a, mul(b, -1)),
  dot = (a, b) => a.reduce((t, v, i) => t + v * b[i], 0),
  norm = (a) => mul(a, 1 / (Math.hypot(...a) || 1)),
  cross = ([x, y, z], [X, Y, Z]) => [y * Z - z * Y, z * X - x * Z, x * Y - y * X];
const invapply = (m, a, t = 1) =>
  [0, 4, 8].map((i) => {
    let ax = m.slice(i, i + 3);
    return dot(ax, sub(a, mul(m.slice(12, 15), t))) / dot(ax, ax);
  });
// Per joint: XZ basis (cosine and sine times scale), pivot X and Z.
// Indices 0..2 have no procedural faces. The grip uses joints 9 and 10.
const placement = [
  null,
  null,
  null,
  [1, 0, 0, 0],
  [1, 0, 0, -39.9375],
  [0.8660647245342341, -0.49993206575642946, -12.882716438316606, -31.617708111231423],
  [1.0825808077092582, -0.6249151066851704, -7.103203398699733, -47.03539698752854],
  [0.8660647245342341, 0.49993206575642946, 12.945228609377523, -31.61770443339485],
  [1.0825809056677926, 0.6249150577059032, 7.18708374853054, -47.094087175602155],
  [0.7071067251374628, -0.70710677411673, -1.1090790321487134, 2.8284279468621207],
  [0.7068628083869354, 0.7073507888257916, 1.1725455258686566, 2.829407143783186],
].map((row) => {
  if (!row) return null;
  const [c, s, x, z] = row;
  return [c, 0, -s, 0, 0, 1, 0, 0, s, 0, c, 0, x, 0, z, 1];
});
const bone = (p, b) => invapply(placement[b], p);

// Coordinates are drawn in the open w13w sample, then inverse-skinned into bind space.
// Each corner carries independent UV, joint, and normal data.
const sat = (v, hi = 1) => Math.max(0, Math.min(v, hi));
const textures = {},
  materials = {},
  partset = {};
function texture(k) {
  return (textures[k] ??= donor(k));
}
function paint(k, tex, rect = [0, 0, 128, 128], tint = [1, 1, 1], rough = 0.51, glow = 0, metal = 0.07) {
  let { w, h } = texture(tex);
  materials[k] = { tex, rect: rect.map((x, i) => x / (i % 2 ? h : w)), tint, rough, glow, metal };
}
for (let n of ['wk405', 'wk407', 'wk391', 'wi549', 'wi529', 'wi855', 'wi950', 'wk039']) paint(n, n);
paint('coal', 'wk407', [56, 2, 79, 14], [0.75, 0.78, 0.87]);
paint('steel', 'wk407', [56, 2, 79, 14], [0.82, 0.85, 0.92], 0.38);
paint('gold', 'wi529', [54, 1, 93, 19], [1, 0.93, 0.84], 0.4);
paint('sun', 'wi529', [65, 45, 95, 73], [1, 0.94, 0.74], 0.36);
paint('ivory', 'wi855', [54, 1, 93, 19], [1, 0.9, 0.85], 0.41);
paint('silver', 'wi855', [65, 45, 95, 73], [0.92, 0.9, 1], 0.38);
paint('plate', 'wi529', [2, 47, 28, 94], [0.9, 1, 1]);
paint('teal', 'wi529', [56, 24, 91, 40], [0.74, 1, 1]);
paint('cyan', 'wi529', [1, 45, 24, 81], [0.82, 1, 1], 0.28, 0.24);
paint('night', 'wi855', [2, 46, 27, 92], [0.77, 0.76, 0.9]);
paint('iron', 'wi855', [60, 24, 93, 40], [0.65, 0.74, 0.89]);
paint('fur', 'wi529', [2, 3, 49, 41], [1, 1, 1], 0.83);
paint('ash', 'wi855', [2, 3, 49, 41], [0.86, 0.81, 0.79], 0.79);
paint('cord', 'wi529', [31, 116, 59, 127], [1, 0.83, 0.85]);
paint('ruby', 'wi529', [31, 116, 59, 127], [1, 0.43, 0.4], 0.31, 0.58);
paint('crimson', 'wi529', [31, 116, 59, 127], [0.98, 0.36, 0.41], 0.36, 0.34);
paint('carmine', 'wi529', [62, 45, 86, 71], [0.86, 0.13, 0.25], 0.28, 0.24);
paint('volta', 'wi529', [67, 24, 86, 39], [0.63, 1, 1], 0.27, 0.62);
paint('obsidian', 'wk391', [34, 12, 56, 108], [0.88, 0.96, 1], 0.34, 0.03);
paint('ceramic', 'wk391', [64, 23, 86, 102], [0.85, 0.95, 1], 0.47, 0.08);
paint('basalt', 'wk391', [35, 11, 55, 108], [0.7, 0.82, 1], 0.38, 0.09);
paint('ebony', 'wk391', [69, 68, 86, 117], [0.67, 0.8, 0.9], 0.58);
paint('slime', 'wk391', [12, 50, 27, 122], [1, 1, 0.58], 0.29, 0.42);
paint('acid', 'wk391', [16, 96, 26, 120], [1, 1, 0.35], 0.24, 0.58);
paint('hot', 'wk391', [16, 93, 26, 120], [1, 0.32, 0.12], 0.32, 0.55);
paint('brass', 'wk039', [9, 4, 61, 18], [1, 0.86, 0.64], 0.35);
paint('midnight', 'wi950', [88, 3, 107, 82], [0.9, 0.7, 0.96]);
paint('gloom', 'wi950', [40, 31, 75, 50], [0.81, 0.63, 0.93]);
paint('amethyst', 'wi950', [96, 15, 115, 56], [0.86, 0.67, 1], 0.35, 0.13);
paint('thorn', 'wi950', [12, 57, 57, 68], [0.74, 0.61, 0.96], 0.42);
paint('blight', 'wi950', [6, 89, 32, 96], [0.92, 0.66, 1], 0.32, 0.42);
paint('ice', 'wk039', [35, 59, 61, 72], [0.76, 1, 1], 0.31, 0.25);
paint('wing', 'wk039', [12, 48, 61, 85], [0.78, 0.89, 0.96], 0.45, 0.03);
paint('snow', 'wk405', [0, 68, 18, 104], [0.92, 0.97, 1], 0.43);
paint('azure', 'wk039', [50, 46, 74, 58], [0.96, 1, 1], 0.32, 0.2);
paint('edge', 'wi549', [25, 50, 50, 68], [0.75, 0.88, 1], 0.36, 0.15);
let M,
  group = 'hinge',
  S = 1;
function start(name) {
  M = { name, ts: [] };
  partset[name] = M;
  S = 1;
}
function uv(mat, u, v) {
  let [x, y, X, Y] = materials[mat].rect;
  return [x + (X - x) * u, y + (Y - y) * v];
}
function face(b, mat, P, U, out = null) {
  let n = cross(sub(P[1], P[0]), sub(P[2], P[0]));
  if (Math.hypot(...n) < 0.00005) return;
  if (out && dot(n, out) < 0) {
    P = [P[0], P[2], P[1]];
    U = [U[0], U[2], U[1]];
    n = mul(n, -1);
  }
  const m = placement[b];
  n = norm([0, 4, 8].map((i) => dot(n, m.slice(i, i + 3))));
  M.ts.push({ group, mat, v: P.map((p, i) => ({ p: bone(p, b), n, uv: uv(mat, ...U[i]), b })) });
}
function quad(b, m, P, U, out) {
  for (let ar of [
    [0, 1, 2],
    [0, 2, 3],
  ])
    face(
      b,
      m,
      ar.map((i) => P[i]),
      ar.map((i) => U[i]),
      out,
    );
}
// Gradients run across each wing tip, bending towards the cutting edge.
// Each stop holds the dark and pale finish at the same position.
function paintWingTips() {
  const stops = [
    [0, 0x24132d, 0xa48148],
    [0.12, 0x7f4388, 0xffe8b8],
    [0.14, 0x300d46, 0x694521],
    [0.22, 0x170923, 0xd1b27a],
    [0.46, 0x311445, 0xf4f0db],
    [0.49, 0x65357a, 0xfffce2],
    [0.51, 0x280937, 0x836443],
    [0.61, 0x4f0d6d, 0xca9035],
    [0.65, 0xb519b2, 0xffde92],
    [0.67, 0xea55f3, 0xfffac4],
    [0.69, 0x240832, 0x8b5222],
    [0.74, 0x140718, 0xb79f6e],
    [0.87, 0x472648, 0xeeecdd],
    [0.94, 0xa965ac, 0xf8fffe],
    [1, 0x2d1241, 0x89bfcd],
  ];
  const w = 128,
    h = 128;
  for (const [name, column] of [
    ['frenzy_tip', 1],
    ['molt_tip', 2],
  ]) {
    const tex = Buffer.alloc(4 * w * h, 255);
    for (let y = 0; y < h; y++)
      for (let x = 0; x < w; x++) {
        const t = x / (w - 1),
          v = y / (h - 1);
        const line = sat(
          v + 0.06 * Math.sin(4 * t + v * 2) + 0.12 * (t - 0.5) + 0.06 * (1 - t) * Math.sin(14 * t + 9 * v),
        );
        let index = 1;
        while (line > stops[index][0]) index++;
        const a = stops[index - 1],
          b = stops[index];
        const f = (line - a[0]) / (b[0] - a[0]);
        const grain = 3 * Math.sin(101 * line + 4 * t) + 2 * Math.cos(258 * line - 7 * t);
        const ridge = Math.max(0, Math.cos(t * 23 + line * 11)) ** 18 * (1 - t) * 18;
        for (let j = 0; j < 3; j++) {
          const shift = 16 - 8 * j;
          tex[4 * (y * w + x) + j] = sat(
            ((a[column] >> shift) & 255) * (1 - f) + ((b[column] >> shift) & 255) * f + grain + ridge,
            255,
          );
        }
      }
    textures[name] = { tex, w, h };
    paint(name, name, [3, 3, 125, 125]);
  }
}

// The donor atlas overlaps several parts. Trace the connected UV island
// from the point of the folded wing instead of selecting a rectangle alone.
function wingTipIsland(vertices, joint) {
  const key = (v) => v[6] + ':' + v[7];
  const links = new Map();
  let tip;
  for (let i = 0; i < vertices.length; i += 3) {
    const tri = vertices.slice(i, i + 3);
    if (!tri.every((v) => v[8] === joint)) continue;
    for (const v of tri) {
      if (!tip || v[2] > tip[2]) tip = v;
      if (!links.has(key(v))) links.set(key(v), new Set());
      for (const u of tri) links.get(key(v)).add(key(u));
    }
  }
  if (!tip) throw new Error('Wing tip missing on joint ' + joint);
  const island = new Set([key(tip)]);
  // Set iteration also visits vertices discovered during traversal.
  for (const id of island) for (const next of links.get(id)) island.add(next);
  return (v) => island.has(key(v));
}

function attachWing(k, keep, joint, shell, tip) {
  const vertices = texture(k).groups.flat();
  const onTip = wingTipIsland(vertices, joint);
  for (let i = 0; i < vertices.length; i += 3) {
    const tri = vertices.slice(i, i + 3);
    if (!tri.every((a) => keep.includes(a[8]))) continue;
    if (k === 'wk405' && tri.some((a) => a[8] === 7 && a[0] < -1)) continue;
    const wing = tri.every((a) => a[8] === joint);
    const point = wing && onTip(tri[0]);
    const mat = point ? tip : wing ? shell : k;
    const corners = tri.map((a) => {
      const [u, v] = a.slice(6, 8);
      // Both tips use x=44..81, y=48..128 in the 128px donor atlas.
      // Turn that island so grain follows the length of the horn.
      const coords = point
        ? uv(mat, (v * 128 - 48) / 80, (u * 128 - 43) / 38)
        : wing
          ? uv(mat, u, v)
          : [u, v];
      return { p: a.slice(0, 3), n: norm(a.slice(3, 6)), uv: coords, b: a[8] };
    });
    const [A, B, C] = corners;
    const reversed = dot(cross(sub(B.p, A.p), sub(C.p, A.p)), add(A.n, add(B.n, C.n))) < 0;
    M.ts.push({ group, mat, v: reversed ? [A, C, B] : corners });
  }
}
// Loft an armoured cross section through [x,z,half-height,half-depth,depth-offset] stations.
function loft(b, mat, L, s = S, N = 8, rot = 0, along = true) {
  let ring = L.map(([x, z, h, d, y = 0]) =>
    Array.from({ length: N }, (_, i) => {
      let a = (Math.PI * 2 * (i + rot)) / N;
      return [x * s, y + d * Math.cos(a), z + h * Math.sin(a)];
    }),
  );
  for (let j = 1; j < L.length; j++)
    for (let i = 0; i < N; i++) {
      let k = (i + 1) % N,
        P = [ring[j - 1][i], ring[j][i], ring[j][k], ring[j - 1][k]];
      let rr = mul(P.reduce(add), 0.25);
      rr[0] = 0;
      rr[1] -= ((L[j][4] || 0) + (L[j - 1][4] || 0)) / 2;
      rr[2] -= (L[j][1] + L[j - 1][1]) / 2;
      let ui = (r, q) => {
        let a = r / (L.length - 1),
          c = 0.5 + 0.499 * Math.sin(((q + rot) * 2 * Math.PI) / N);
        return along ? [a, c] : [c, a];
      };
      quad(
        b,
        typeof mat == 'string' ? mat : mat(j, i),
        P,
        [ui(j - 1, i), ui(j, i), ui(j, k), ui(j - 1, k)],
        rr,
      );
    }
  for (let j of [0, L.length - 1]) {
    let [x, z, h, d, y = 0] = L[j];
    for (let i = 0; i < N; i++)
      face(
        b,
        typeof mat == 'string' ? mat : mat(j || 1, i),
        [[x * s, y, z], ring[j][i], ring[j][(i + 1) % N]],
        [
          [0.5, 0.5],
          [0.1, 0.5],
          [0.9, 0.87],
        ],
        [Math.sign((j ? 1 : -1) * s * (L.at(-1)[0] - L[0][0])), 0, 0],
      );
  }
}
// A tapered relief. The back and front are independently skinned to allow open-work edges.
function scale(b, mat, xy, base, thick, s = S, center = null, side = 'coal', flip = false, two = true) {
  const xs = xy.map((v) => v[0]),
    zs = xy.map((v) => v[1]),
    xc = Math.min(...xs),
    zc = Math.min(...zs),
    xd = Math.max(...xs) - xc,
    zd = Math.max(...zs) - zc;
  let c = center || mul(xy.reduce(add), 1 / xy.length);
  function uv1([x, z]) {
    return flip ? [1 - (z - zc) / zd, (x - xc) / xd] : [(x - xc) / xd, 1 - (z - zc) / zd];
  }
  for (let f of two ? [1, -1] : [1]) {
    const p = (v, y) => [v[0] * s, y * f, v[1]];
    const outer = xy.map((v, i) => p(v, typeof base == 'number' ? base : base[i]));
    const avg = typeof base == 'number' ? base : base.reduce((a, b) => a + b) / base.length,
      peak = p(c, avg + thick);
    for (let i = 0; i < xy.length; i++) {
      let j = (i + 1) % xy.length,
        a = outer[i],
        q = outer[j],
        uvs = [uv1(xy[i]), uv1(xy[j]), uv1(c)];
      face(b, Array.isArray(mat) ? mat[i % mat.length] : mat, [a, q, peak], uvs, [0, f, 0]);
      let out = cross(sub(a, q), [0, 1, 0]);
      if (dot(out, sub(a, peak)) < 0) out = mul(out, -1);
      let inner = (v) => [v[0], two ? 0 : v[1] - 2 * f, v[2]];
      if (two && avg > 10 && side) {
        inner = (v) => [v[0], Math.max(0, Math.abs(v[1]) - Math.max(6, thick * 1.3)) * f, v[2]];
      }
      if (side)
        quad(
          b,
          side,
          [a, q, inner(q), inner(a)],
          [
            [0, 0],
            [1, 0],
            [1, 1],
            [0, 1],
          ],
          out,
        );
      if (side && (!two || avg > 10))
        face(b, side || mat, [inner(a), inner(q), inner(peak.map((v, i) => (i == 1 ? avg * f : v)))], uvs, [
          0,
          -f,
          0,
        ]);
    }
  }
}
// A sharpened rail, spanning two profile lines, with integral edge and raised fuller.
function rail(b, L, ms, s = S) {
  let rings = L.map(([x, z, X, Z, h]) =>
    [
      [0, 0],
      [0.11, 0.55],
      [0.35, 1],
      [0.69, 0.64],
      [0.76, 0.48],
      [0.91, 0.21],
      [1, 0],
      [0.91, -0.21],
      [0.76, -0.48],
      [0.69, -0.64],
      [0.35, -1],
      [0.11, -0.55],
    ].map(([t, d]) => [s * ((1 - t) * x + t * X), d * h, z * (1 - t) + Z * t]),
  );
  for (let i = 1; i < L.length; i++)
    for (let j = 0; j < 12; j++) {
      let k = (j + 1) % 12,
        l = j < 6 ? j : 11 - j;
      let p = [rings[i - 1][j], rings[i][j], rings[i][k], rings[i - 1][k]],
        o = [0, j < 6 ? 1 : -1, 0],
        u = (i - 1) / (L.length - 1),
        v = i / (L.length - 1);
      quad(
        b,
        ms[l],
        p,
        [
          [u, 0],
          [v, 0],
          [v, 1],
          [u, 1],
        ],
        o,
      );
    }
}
function tube(b, mat, A, B, r, R = r, n = 10) {
  let t = norm(sub(B, A)),
    u = norm(cross(t, Math.abs(t[1]) < 0.99 ? [0, 1, 0] : [0, 0, 1])),
    v = cross(t, u);
  let dir = (i) => add(mul(u, Math.cos((i * 2 * Math.PI) / n)), mul(v, Math.sin((i * 2 * Math.PI) / n)));
  for (let i = 0; i < n; i++) {
    let a = dir(i),
      c = dir(i + 1),
      P = [add(A, mul(a, r)), add(B, mul(a, R)), add(B, mul(c, R)), add(A, mul(c, r))];
    quad(
      b,
      mat,
      P,
      [
        [0, i / n],
        [1, i / n],
        [1, (i + 1) / n],
        [0, (i + 1) / n],
      ],
      a,
    );
    face(
      b,
      mat,
      [A, P[0], P[3]],
      [
        [0.5, 0.5],
        [0, 1],
        [1, 0],
      ],
      mul(t, -1),
    );
    face(
      b,
      mat,
      [B, P[1], P[2]],
      [
        [0.5, 0.5],
        [0, 1],
        [1, 0],
      ],
      t,
    );
  }
}
function rim(b, mat, x, z, y, r, len, small = r, n = 10) {
  for (let f of [1, -1]) tube(b, mat, [x, f * y, z], [x, f * (y + len), z], r, small, n);
}
function grip(theme) {
  group = 'split_grip';
  const cap = theme === 'zin' ? 'sun' : 'steel',
    wrap = theme === 'zin' ? 'cord' : theme === 'chaos' ? 'midnight' : 'ceramic';
  for (const s of [-1, 1]) {
    let b = s == 1 ? 10 : 9;
    for (let [x, X, z, Z, r, R, m] of [
      [1, 133, 0, 0, 3, 3, 'coal'],
      [13, 50, 0, 0, 3.25, 3.25, 'steel'],
      [57, 101, 0, 0, 3.95, 3.95, wrap],
      [107, 126, 0, 0, 3.25, 3.25, 'steel'],
      [127, 135, 0, 0, 5, 5, cap],
    ])
      tube(b, m, [x * s, 0, z], [X * s, 0, Z], r, R, 10);
    for (let x of [55, 101]) tube(b, cap, [s * (x - 1), 0, 0], [s * (x + 2), 0, 0], 4.54, 4.54);
    if (theme == 'zin')
      for (let i = 0; i < 8; i++)
        tube(b, 'cord', [s * (57 + 5.4 * i), 0, 0], [s * (59 + 5.4 * i), 0, 0], 4.25, 3.95, 8);
    for (let x of [14, 48, 111, 125]) tube(b, cap, [x * s, 0, 0], [(x + 1.75) * s, 0, 0], 3.7, 3.7, 8);
  }
  tube(3, 'coal', [-12, 0, 0], [12, 0, 0], 6, 6);
  rim(3, cap, 0, 0, 3, 9, 5, 7, 8);
  rim(3, 'coal', 0, 0, 7, 4, 2.6, 3, 6);
}

// M05
function zinogre() {
  start('M05');
  grip('zin');
  for (let s of [-1, 1]) {
    S = s;
    const j = s == 1 ? 7 : 5,
      k = j + 1,
      L = s < 0,
      metal = L ? 'sun' : 'silver',
      gold = L ? 'gold' : 'ivory',
      hide = L ? 'plate' : 'night',
      scaleBlue = L ? 'teal' : 'iron',
      light = L ? 'volta' : 'crimson',
      edge = L ? 'cyan' : 'carmine',
      fur = L ? 'fur' : 'ash';
    group = L ? 'ouga' : 'rouga';
    loft(
      j,
      hide,
      [
        [12, -66, 17, 9],
        [32, -63, 24, 19],
        [62, -55, 20, 23],
        [92, -46, 20, 21],
        [115, -33, 19, 17],
        [140, -25, 21, 15],
        [160, -21, 15, 10],
        [182, -11, 2, 0.6],
      ],
      s,
      10,
      0,
      false,
    );
    // rocker around the sliding spindle
    loft(j, 'steel', [
      [109, -26, 7, 6],
      [120, -17, 12, 12],
      [125, -11, 13, 13],
      [138, -10, 14, 12],
      [147, -13, 8, 6],
    ]);
    rim(j, gold, s * 130, -10, 10, 9, 4, 6, 8);
    rim(j, hide, s * 130, -10, 14, 5.2, 2, 4, 8);
    // upper antler
    scale(
      j,
      gold,
      [
        [135, -23],
        [159, -9],
        [182, -1],
        [190, 11],
        [188, -10],
        [176, -24],
        [148, -35],
      ],
      [5, 6, 4, 1.1, 3, 5, 7],
      6,
      s,
      [168, -16],
      hide,
    );
    scale(
      j,
      hide,
      [
        [148, -22],
        [173, -13],
        [184, -8],
        [176, -20],
        [153, -32],
      ],
      9,
      2,
      s,
      [167, -20],
      hide,
    );
    // long outer crescent. The blade throat stays detached from the mantle.
    group += '_cutting_edge';
    rail(
      k,
      [
        [14, -121, 14, -121, 0],
        [29, -104, 35, -128, 5.3],
        [58, -91, 65, -126, 8.4],
        [95, -80, 101, -115, 8.8],
        [126, -67, 137, -96, 7],
        [153, -52, 166, -70, 5],
        [174, -38, 187, -46, 3.5],
        [198, -13, 198, -13, 0],
      ],
      ['coal', metal, hide, light, edge, light],
    );
    // angular inner seats
    scale(
      k,
      metal,
      [
        [28, -73],
        [60, -60],
        [53, -86],
        [45, -105],
        [32, -93],
      ],
      7,
      4,
      s,
      [41, -83],
      hide,
    );
    scale(
      k,
      hide,
      [
        [32, -74],
        [53, -69],
        [46, -83],
        [43, -99],
      ],
      10,
      3,
      s,
      [42, -82],
      hide,
    );
    scale(
      k,
      scaleBlue,
      [
        [136, -40],
        [169, -19],
        [165, -39],
        [156, -61],
        [149, -50],
      ],
      6,
      4,
      s,
      [155, -42],
      hide,
    );
    scale(
      k,
      metal,
      [
        [156, -30],
        [164, -34],
        [157, -54],
        [156, -43],
      ],
      8,
      3,
      s,
      [159, -39],
      hide,
    );
    group = L ? 'ouga_mantle' : 'rouga_mantle';
    // layered upturned mane
    for (let i = 0; i < 6; i++) {
      let x = 16 + i * 10,
        z0 = -33 + i * 2.3,
        y = 8 + i * 1.4,
        h = i < 3 ? 25 - i * 1.5 : 19 - (i - 3) * 2;
      scale(
        j,
        fur,
        [
          [x - 7, z0 - 19],
          [x - 6, z0 + 2],
          [x + 3, z0 + h],
          [x + 6, z0 + h - 9],
          [x + 10, z0 + h - 4],
          [x + 13, z0 - 8],
          [x + 7, z0 - 22],
        ],
        [y - 5, y, y - 5, y - 3, y - 4, y + 1, y + 1],
        5,
        s,
        [x + 4, z0 - 4],
        'steel',
        true,
      );
    }
    for (let i = 0; i < 5; i++) {
      let x = 119 - 18 * i,
        z0 = -34 - 6.6 * i,
        y = 14 + Math.min(4, i) * 1.1;
      scale(
        j,
        i % 2 ? hide : scaleBlue,
        [
          [x - 17, z0 - 1],
          [x - 12, z0 + 15],
          [x + 26, z0 + 23],
          [x + 15, z0 + 10],
          [x + 23, z0 + 7],
          [x + 1, z0 - 12],
          [x - 16, z0 - 13],
        ],
        y,
        7,
        s,
        [x - 1, z0 + 4],
        hide,
        true,
      );
    }
    // two broad lightning shaped gold flanges, each built on a keel
    for (let i = 0; i < 3; i++) {
      let x = 120 - i * 31,
        z0 = -41 - 11.8 * i,
        y = 17 + i * 2.4;
      scale(
        j,
        [gold, metal, gold, metal, gold, metal, gold],
        [
          [x - 19, z0 - 8],
          [x - 16, z0 + 6],
          [x + 41, z0 + 23],
          [x + 25, z0 + 8],
          [x + 35, z0 + 9],
          [x + 15, z0 - 6],
          [x - 12, z0 - 17],
        ],
        [y, y + 1, y - 4, y, y - 3, y, y],
        8.4,
        s,
        [x + 2, z0],
        hide,
      );
      scale(
        j,
        light,
        [
          [x - 14, z0 - 10],
          [x + 12, z0 - 4],
          [x + 5, z0 - 9],
          [x + 21, z0 - 6],
          [x + 2, z0 - 14],
          [x + 4, z0 - 10],
        ],
        y + 3.5,
        1.3,
        s,
        [x + 1, z0 - 8],
        'coal',
      );
    }
    for (let i = 0; i < 3; i++) {
      let x = 117 - i * 31,
        z0 = -42 - 11.8 * i,
        y = 19 + i * 2.3;
      scale(
        j,
        light,
        [
          [x - 10, z0 + 4],
          [x + 9, z0 + 9],
          [x + 3, z0 + 4],
          [x + 24, z0 + 8],
          [x + 1, z0 - 1],
          [x + 4, z0 + 4],
        ],
        [y + 4, y + 2, y + 5, y + 2, y + 6, y + 6],
        2,
        s,
        [x + 4, z0 + 5],
        hide,
      );
    }
    // double horn near the spine
    scale(
      j,
      metal,
      [
        [34, -38],
        [48, -12],
        [69, -5],
        [61, -15],
        [49, -39],
      ],
      17,
      5,
      s,
      [49, -22],
      hide,
    );
    scale(
      j,
      gold,
      [
        [84, -27],
        [92, -10],
        [110, -6],
        [103, -15],
        [91, -30],
      ],
      16,
      4,
      s,
      [94, -18],
      hide,
    );
    // central fur flares
    for (let i = 0; i < 4; i++) {
      let x = 7 + i * 7;
      scale(
        4,
        fur,
        [
          [x - 6, -43 - i * 3],
          [x - 3, -20 - i * 5],
          [x + 11, -7 - i * 6],
          [x + 9, -22 - i * 5],
          [x + 16, -16 - i * 6],
          [x + 9, -46 - i * 4],
        ],
        14 + i,
        6,
        s,
        [x + 2, -29 - i * 6],
        hide,
        true,
      );
    }
  }
  S = 1;
  group = 'thunder_keystone';
  loft(4, 'coal', [
    [-33, -64, 17, 17],
    [-19, -62, 33, 24],
    [0, -61, 41, 25],
    [19, -62, 33, 24],
    [33, -64, 17, 17],
  ]);
  for (const s of [-1, 1]) {
    let h = s < 0 ? 'plate' : 'night',
      a = s < 0 ? 'sun' : 'silver';
    scale(
      4,
      h,
      [
        [0, -23],
        [24, -39],
        [35, -62],
        [23, -87],
        [0, -110],
      ],
      [17, 22, 24, 20, 7],
      12,
      s,
      [13, -63],
      a,
    );
    scale(
      4,
      a,
      [
        [0, -99],
        [17, -74],
        [32, -69],
        [24, -87],
        [0, -112],
      ],
      [13, 31, 26, 21, 12],
      5,
      s,
      [15, -85],
      h,
    );
    scale(
      4,
      h,
      [
        [0, -30],
        [14, -44],
        [15, -59],
        [0, -78],
      ],
      29,
      6,
      s,
      [6, -50],
      h,
    );
    for (let f of [-1, 1]) tube(4, 'cord', [-s * 15, 35.1 * f, -40], [s * 15, 35.1 * f, -68], 1.8, 1.8, 6);
  }
  for (let f of [1, -1])
    for (let x of [-15, 15])
      for (let z of [-40, -68]) tube(4, 'cord', [x, 35 * f, z], [x, 24 * f, z], 1.8, 2, 6);
  rim(4, 'gold', 0, -53, 34, 6, 4, 5, 6);
  rim(4, 'coal', 0, -53, 38, 3, 1.5, 2, 6);
}
// M06
function chaoticGore() {
  start('M06');
  grip('chaos');
  paintWingTips();
  group = 'chaos_dark_half';
  attachWing('wk407', [4, 5, 6], 5, 'gloom', 'frenzy_tip');
  group = 'chaos_pale_half';
  attachWing('wk405', [7, 8], 7, 'wing', 'molt_tip');
  for (let s of [-1, 1]) {
    S = s;
    let a = s < 0,
      j = a ? 5 : 7,
      k = j + 1,
      h = a ? 'midnight' : 'snow',
      g = a ? 'blight' : 'ice',
      m = a ? 'thorn' : 'brass',
      u = a ? 'gloom' : 'wing';
    group = a ? 'frenzy' : 'molt';
    // splice the original wing socket onto the split grip
    loft(
      j,
      'steel',
      [
        [110, -12, 4, 4],
        [121, -8, 8, 6],
        [131, -6, 10, 7],
        [139, -11, 6, 5],
      ],
      s,
      8,
    );
    // broken sensory horns and asymmetric wing fingers
    if (a) {
      for (let i = 0; i < 4; i++) {
        let x = 40 + i * 20,
          z = -52 + 5 * i,
          d = [41, 23, 32, 17][i],
          y = 20 - i * 1.4;
        scale(
          j,
          ['midnight', 'amethyst', 'thorn', 'midnight'],
          [
            [x - 13, z - 11],
            [x - 8, z + 13],
            [x + 6, z + d],
            [x + 22, z + d + 3],
            [x + 8, z + d - 9],
            [x + 9, z + 5],
            [x + 17, z - 5],
            [x + 4, z - 14],
          ],
          [y - 3, y - 3, y - 7, y - 6, y - 2, y, y + 1, y],
          8,
          s,
          [x + 2, z + 5],
          'midnight',
        );
        scale(
          j,
          g,
          [
            [x - 9, z + 2],
            [x + 5, z + d - 8],
            [x + 2, z + 8],
            [x + 11, z + 4],
            [x + 4, z - 3],
          ],
          [y + 2, y - 2, y + 8, y + 5, y + 5],
          3,
          s,
          [x + 2, z + 5],
          h,
        );
      }
    } else {
      for (let i = 0; i < 4; i++) {
        let x = 37 + 18 * i,
          z = -62 + 6.4 * i,
          y = 20 - i,
          d = [39, 32, 37, 24][i];
        scale(
          j,
          i % 2 ? 'wing' : 'snow',
          [
            [x - 12, z - 11],
            [x - 9, z + 12],
            [x + 10, z + d],
            [x + 33 - i * 3, z + d + 10 - i * 2],
            [x + 14, z + 2],
            [x + 4, z - 9],
          ],
          y,
          5,
          s,
          [x + 4, z + 9],
          'brass',
        );
        scale(
          j,
          m,
          [
            [x - 9, z - 4],
            [x - 7, z + 12],
            [x + 10, z + d],
            [x - 2, z + 10],
          ],
          y + 2,
          2,
          s,
          [x - 4, z + 13],
          'snow',
        );
      }
    }
    for (let i = 0; i < 3; i++) {
      let x = 49 + 34 * i,
        z = -76 + i * 12,
        y = 22 - i * 2;
      scale(
        j,
        a ? 'amethyst' : 'snow',
        [
          [x - 12, z - 5],
          [x + 7, z + 11],
          [x + 47, z + 20],
          [x + 19, z - 2],
          [x + 2, z - 8],
        ],
        y,
        3,
        s,
        [x + 12, z + 3],
        h,
      );
      scale(
        j,
        g,
        [
          [x - 8, z - 6],
          [x + 17, z + 1],
          [x + 50, z + 19],
          [x + 13, z - 6],
        ],
        y + 1.5,
        2,
        s,
        [x + 10, z - 2],
        h,
      );
    }
    // change just the cutting facet
    rail(
      k,
      [
        [9, -114, 9, -114, 0],
        [39, -105, 43, -135, 5.5],
        [85, -92, 94, -127, 6.7],
        [128, -72, 141, -108, 6.35],
        [163, -43, 173, -78, 4],
        [192, -22, 192, -22, 0],
      ],
      [h, u, m, g, g, a ? 'thorn' : 'azure'],
    );
    // split escutcheon
    scale(
      4,
      h,
      [
        [0, -33],
        [29, -51],
        [33, -73],
        [19, -93],
        [0, -118],
      ],
      [24, 25, 28, 23, 15],
      16,
      s,
      [17, -68],
      m,
    );
    scale(
      4,
      a ? 'amethyst' : 'snow',
      [
        [0, -48],
        [25, -58],
        [19, -81],
        [0, -106],
      ],
      [33, 34, 34, 23],
      10,
      s,
      [11, -72],
      h,
    );
    scale(
      4,
      g,
      [
        [0, -55],
        [10, -70],
        [7, -78],
        [0, -90],
      ],
      39,
      5,
      s,
      [4, -72],
      h,
    );
    scale(
      4,
      m,
      [
        [17, -66],
        [21, -42],
        [47, -27],
        [32, -50],
        [31, -73],
      ],
      28,
      8,
      s,
      [25, -51],
      h,
    );
  }
  S = 1;
}
// M10
function brachydios() {
  start('M10');
  grip('blast');
  for (let s of [-1, 1]) {
    S = s;
    group = s < 0 ? 'fist_left' : 'fist_right';
    let j = s < 0 ? 5 : 7,
      k = j + 1;
    loft(
      j,
      'basalt',
      [
        [15, -67, 20, 11],
        [39, -63, 31, 20],
        [65, -56, 29, 23],
        [92, -47, 27, 21],
        [125, -38, 25, 22],
        [155, -32, 23, 17],
        [176, -28, 16, 12],
      ],
      s,
      8,
      0,
      false,
    );
    // shock absorber
    for (let i = 0; i < 3; i++) {
      let x = 113 + i * 10;
      tube(j, 'steel', [x * s, 0, -34], [(x + 5) * s, 0, -3], 7, 6, 8);
    }
    loft(
      j,
      'ceramic',
      [
        [105, -16, 6, 7],
        [118, -8, 13, 13],
        [138, -7, 13, 14],
        [151, -13, 5, 9],
      ],
      s,
      8,
      0.5,
      false,
    );
    // the original Raging Brachydios fist surface with a modified cross-section
    for (let id of [0, 2]) {
      const src = texture('wk391').groups[id];
      for (let t = 0; t < src.length; t += 3) {
        let tri = src.slice(t, t + 3);
        if (id == 2 && tri.every((v) => v[0] < 1)) continue;
        let map = ([x, y, z]) => [(143 + x * 1.14) * s, (y + 16) * 1.37, -37 + z * 1.26 + 0.19 * x];
        let P = tri.map(map),
          N = tri.map((v) => v.slice(3, 6)),
          O = N.reduce(add);
        let side = [s * O[0], O[1], O[2]];
        face(
          j,
          'wk391',
          P,
          tri.map((v) => v.slice(6, 8)),
          side,
        );
      }
    }
    for (let i = 0; i < 3; i++) {
      let x = 88 - i * 23,
        z = -54 - i * 7,
        y = 21 - i;
      scale(
        j,
        ['obsidian', 'basalt', 'ceramic'],
        [
          [x - 17, z + 7],
          [x - 25, z + 33],
          [x - 5, z + 24],
          [x + 12, z + 20],
          [x + 30, z + 3],
          [x + 19, z - 16],
          [x - 5, z - 19],
          [x - 15, z - 12],
        ],
        [y - 3, 7, y - 4, y + 2, y + 4, y - 3, y - 1, y - 4],
        12,
        s,
        [x - 4, z + 4],
        'ebony',
        true,
      );
      scale(
        j,
        'edge',
        [
          [x - 16, z + 11],
          [x - 23, z + 30],
          [x - 5, z + 21],
          [x + 4, z + 17],
          [x - 9, z + 17],
        ],
        [y, 9, y, y + 6, y + 4],
        2.5,
        s,
        [x - 12, z + 19],
        'ebony',
        true,
      );
    }
    // raised lower mandible and broad cutting surface
    group = s < 0 ? 'breaker_left' : 'breaker_right';
    scale(
      k,
      'basalt',
      [
        [37, -64],
        [85, -68],
        [112, -66],
        [145, -57],
        [170, -55],
        [157, -73],
        [118, -87],
        [52, -93],
      ],
      [7, 12, 12, 12, 5, 4, 7, 7],
      9,
      s,
      [99, -78],
      'ebony',
      true,
    );
    rail(
      k,
      [
        [18, -117, 18, -117, 0],
        [34, -94, 39, -127, 8],
        [70, -90, 73, -136, 13],
        [97, -83, 111, -128, 12],
        [131, -73, 148, -109, 9],
        [154, -61, 177, -75, 7],
        [179, -42, 179, -42, 0],
      ],
      ['coal', 'obsidian', 'ceramic', 'edge', 'basalt', 'slime'],
    );
    // articulated pressure teeth
    for (let i = 0; i < 3; i++) {
      let x = 50 + 32 * i,
        z = -94 + 7 * i,
        y = 10;
      scale(
        k,
        'obsidian',
        [
          [x - 13, z + 8],
          [x + 11, z + 13],
          [x + 20, z + 2],
          [x + 10, z - 19],
          [x - 4, z - 22],
          [x - 18, z - 7],
        ],
        y,
        6,
        s,
        [x, z - 5],
        'steel',
        true,
      );
      scale(
        k,
        i == 1 ? 'hot' : 'slime',
        [
          [x - 15, z - 9],
          [x, z - 14],
          [x + 12, z - 13],
          [x + 6, z - 22],
          [x - 4, z - 24],
        ],
        y + 1,
        3,
        s,
        [x, z - 18],
        'ebony',
        true,
      );
    }
  }
  S = 1;
  group = 'pile_driver';
  loft(
    4,
    'obsidian',
    [
      [-40, -66, 21, 19],
      [-23, -65, 34, 26],
      [0, -66, 47, 29],
      [23, -65, 34, 26],
      [40, -66, 21, 19],
    ],
    1,
    8,
    0.5,
    false,
  );
  for (let s of [-1, 1]) {
    scale(
      4,
      'basalt',
      [
        [0, -20],
        [36, -31],
        [40, -60],
        [30, -88],
        [0, -103],
      ],
      22,
      14,
      s,
      [21, -56],
      'ebony',
      true,
    );
    scale(
      4,
      'ceramic',
      [
        [7, -37],
        [21, -21],
        [35, -15],
        [28, -57],
        [19, -73],
      ],
      26,
      10,
      s,
      [22, -44],
      'ebony',
      true,
    );
    scale(
      4,
      'edge',
      [
        [15, -74],
        [26, -47],
        [31, -54],
        [24, -80],
        [20, -86],
      ],
      [33, 34, 34, 29, 27],
      3,
      s,
      [23, -67],
      'ebony',
      true,
    );
  }
  scale(
    4,
    'obsidian',
    [
      [-15, -38],
      [0, -25],
      [15, -38],
      [20, -89],
      [12, -122],
      [-12, -122],
      [-20, -89],
    ],
    [27, 25, 27, 26, 14, 14, 26],
    18,
    1,
    [0, -78],
    'ceramic',
    true,
  );
  scale(
    4,
    'slime',
    [
      [-18, -87],
      [-9, -95],
      [0, -81],
      [10, -99],
      [18, -90],
      [15, -123],
      [0, -131],
      [-15, -123],
    ],
    [30, 36, 41, 34, 30, 19, 18, 19],
    10,
    1,
    [0, -112],
    'slime',
    true,
  );
  scale(
    4,
    'hot',
    [
      [-14, -116],
      [-6, -121],
      [3, -112],
      [13, -121],
      [0, -131],
    ],
    [24, 29, 37, 24, 19],
    5,
    1,
    [0, -123],
    'slime',
    true,
  );
}

function writeGlb(m) {
  let d = {
    asset: { version: '2.0', generator: 'MHF-Z local design study / w13w' },
    scene: 0,
    scenes: [{ nodes: [0, 11] }],
    nodes: [],
    meshes: [{ name: m.name, primitives: [] }],
    skins: [],
    accessors: [],
    bufferViews: [],
    buffers: [],
    materials: [],
    textures: [],
    images: [],
  };
  let blobs = [],
    bytes = 0;
  function view(b, target) {
    let v = { buffer: 0, byteOffset: bytes, byteLength: b.length };
    if (target) v.target = target;
    let pad = -b.length & 3;
    blobs.push(b, Buffer.alloc(pad));
    bytes += b.length + pad;
    return d.bufferViews.push(v) - 1;
  }
  function attr(rows, type, comp = 5126, target) {
    let ctor = { 5126: Float32Array, 5121: Uint8Array, 5123: Uint16Array }[comp],
      a = new ctor(rows.flat());
    if (a.some((q) => !Number.isFinite(q))) throw Error('invalid attribute');
    let o = {
      type,
      componentType: comp,
      count: rows.length,
      bufferView: view(Buffer.from(a.buffer), target),
    };
    if (type === 'VEC3' || type === 'SCALAR') {
      let k = a.length / rows.length;
      o.min = Array(k).fill(Infinity);
      o.max = Array(k).fill(-Infinity);
      for (let i = 0; i < a.length; i++) {
        o.min[i % k] = Math.min(o.min[i % k], a[i]);
        o.max[i % k] = Math.max(o.max[i % k], a[i]);
      }
    }
    return d.accessors.push(o) - 1;
  }
  let texIDs = new Map(),
    matIDs = new Map();
  function material(k) {
    if (matIDs.has(k)) return matIDs.get(k);
    let ma = materials[k];
    if (!texIDs.has(ma.tex)) {
      let t = texture(ma.tex);
      let source =
        d.images.push({ name: ma.tex, mimeType: 'image/png', bufferView: view(png(t.tex, t.w, t.h)) }) - 1;
      texIDs.set(ma.tex, d.textures.push({ source }) - 1);
    }
    let tex = { index: texIDs.get(ma.tex) };
    let desc = {
      name: k,
      doubleSided: true,
      pbrMetallicRoughness: {
        baseColorTexture: tex,
        baseColorFactor: [...ma.tint.map((t) => t * t), 1],
        metallicFactor: ma.metal,
        roughnessFactor: ma.rough,
      },
    };
    if (ma.glow) {
      desc.emissiveTexture = tex;
      desc.emissiveFactor = ma.tint.map((c) => sat(c * c * ma.glow));
    }
    const T = texture(ma.tex);
    if (T.tex.some((x, i) => i % 4 === 3 && x < 110)) {
      desc.alphaMode = 'MASK';
      desc.alphaCutoff = 0.43;
    }
    let idx = d.materials.push(desc) - 1;
    matIDs.set(k, idx);
    return idx;
  }
  const ib = rig.map((b) => b.inverse);
  d.nodes = rig.map((b, i) => ({ name: 'FSKL_' + i, matrix: b.local }));
  rig.forEach(({ parent }, i) => {
    if (parent !== null) (d.nodes[parent].children ??= []).push(i);
  });
  d.nodes.push({ name: m.name, mesh: 0, skin: 0 });
  d.skins.push({
    name: 'w13w',
    skeleton: 0,
    inverseBindMatrices: attr(ib, 'MAT4'),
    joints: ib.map((_, i) => i),
  });
  let batches = new Map();
  for (let t of m.ts) {
    let key = t.group + ':' + t.mat;
    if (!batches.has(key)) batches.set(key, []);
    batches.get(key).push(t);
  }
  for (let batch of batches.values()) {
    let corners = [],
      ids = new Map(),
      idx = [];
    for (let t of batch)
      for (let v of t.v) {
        let k = [...v.p, ...v.n, ...v.uv, v.b].join(':');
        if (!ids.has(k)) {
          ids.set(k, corners.length);
          corners.push(v);
        }
        idx.push([ids.get(k)]);
      }
    let attributes = {
      POSITION: attr(
        corners.map((v) => v.p),
        'VEC3',
        5126,
        34962,
      ),
      NORMAL: attr(
        corners.map((v) => v.n),
        'VEC3',
        5126,
        34962,
      ),
      TEXCOORD_0: attr(
        corners.map((v) => v.uv),
        'VEC2',
        5126,
        34962,
      ),
      JOINTS_0: attr(
        corners.map((v) => [v.b, 0, 0, 0]),
        'VEC4',
        5121,
        34962,
      ),
      WEIGHTS_0: attr(
        corners.map((v) => [1, 0, 0, 0]),
        'VEC4',
        5126,
        34962,
      ),
    };
    d.meshes[0].primitives.push({
      attributes,
      mode: 4,
      indices: attr(idx, 'SCALAR', 5123, 34963),
      material: material(batch[0].mat),
      extras: { component: batch[0].group },
    });
  }
  d.buffers = [{ byteLength: bytes }];
  let json = Buffer.from(JSON.stringify(d));
  json = Buffer.concat([json, Buffer.alloc(-json.length & 3, 32)]);
  let data = Buffer.concat(blobs),
    le = (x) => {
      let q = Buffer.alloc(4);
      q.writeUInt32LE(x);
      return q;
    };
  let glb = Buffer.concat([
    Buffer.from('glTF'),
    le(2),
    le(28 + json.length + bytes),
    le(json.length),
    Buffer.from('JSON'),
    json,
    le(bytes),
    Buffer.from('BIN\0'),
    data,
  ]);
  fs.writeFileSync(path.join(dir, m.name + '.glb'), glb);
  console.log(m.name, m.ts.length, 'triangles', texIDs.size, 'textures');
}
zinogre();
chaoticGore();
brachydios();
for (const model of Object.values(partset)) writeGlb(model);
