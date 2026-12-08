// The Android launcher icons, one per colour of src/theme/colours.json on the
// dark tile and on black, as vector drawables an activity alias points at
// (see setAppIcon in BridgePlugin.kt).
//
// The mark is the geometry of src/components/layout/Logo.tsx, with the same
// per-blade gradients, on the 108dp adaptive-icon canvas. Its disc spans 69%
// of the 72dp a launcher shows.
//
//   node scripts/generate/launcher-icons.mjs

import { mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const res = join(root, 'src-tauri/gen/android/app/src/main/res');
const table = JSON.parse(readFileSync(join(root, 'src/theme/colours.json'), 'utf8'));

const CANVAS = 108;
const CENTRE = CANVAS / 2;
const RADIUS = (72 * 0.69) / 2;

// As in Logo.tsx, all as a fraction of the disc's diameter.
const BLADES = 8;
const INNER_R = 0.3;
const SEAM_W = 0.058;
const PLUS_SPAN = 0.3;
const PLUS_W = 0.1;
const STEP = (2 * Math.PI) / BLADES;
const FIRST = -Math.PI / 2 + STEP;
const LIGHT = (-125 * Math.PI) / 180;

const dot = (a, b) => a[0] * b[0] + a[1] * b[1];
const f = (n) => (Math.round(n * 100) / 100).toFixed(2);
const at = ([x, y]) => `${f(CENTRE + x)},${f(CENTRE + y)}`;

function toRim(point, along) {
  const b = dot(point, along);
  const t = -b + Math.sqrt(b * b - dot(point, point) + RADIUS * RADIUS);
  return [point[0] + along[0] * t, point[1] + along[1] * t];
}

function blade(index) {
  const normal = (i) => [Math.cos(FIRST + i * STEP), Math.sin(FIRST + i * STEP)];
  const along = (i) => [-Math.sin(FIRST + i * STEP), Math.cos(FIRST + i * STEP)];
  const diameter = RADIUS * 2;
  const apothem = diameter * INNER_R * Math.cos(STEP / 2);
  const halfSeam = (diameter * SEAM_W) / 2;
  const n1 = normal(index);
  const n2 = normal(index + 1);
  const c1 = apothem - halfSeam;
  const c2 = apothem + halfSeam;
  const det = n1[0] * n2[1] - n1[1] * n2[0];
  const tip = [(c1 * n2[1] - c2 * n1[1]) / det, (n1[0] * c2 - n2[0] * c1) / det];
  const near = toRim(tip, along(index));
  const far = toRim(tip, along(index + 1));
  const middle = Math.atan2(near[1] + far[1], near[0] + far[0]);
  return {
    path: `M${at(tip)}L${at(near)}A${f(RADIUS)},${f(RADIUS)} 0 0,1 ${at(far)}Z`,
    from: tip,
    to: [RADIUS * Math.cos(middle), RADIUS * Math.sin(middle)],
    lit: 0.5 + 0.5 * Math.cos(middle - LIGHT),
  };
}

const PIECES = Array.from({ length: BLADES }, (_, i) => blade(i));
const HALF = RADIUS * PLUS_SPAN;
const ARM = RADIUS * PLUS_W;
const CORNER = ARM * 0.42;

function roundRect(x, y, w, h, r) {
  return `M${f(x + r)},${f(y)}H${f(x + w - r)}A${f(r)},${f(r)} 0 0,1 ${f(x + w)},${f(y + r)}`
    + `V${f(y + h - r)}A${f(r)},${f(r)} 0 0,1 ${f(x + w - r)},${f(y + h)}`
    + `H${f(x + r)}A${f(r)},${f(r)} 0 0,1 ${f(x)},${f(y + h - r)}`
    + `V${f(y + r)}A${f(r)},${f(r)} 0 0,1 ${f(x + r)},${f(y)}Z`;
}
const PLUS = [
  roundRect(CENTRE - HALF, CENTRE - ARM, HALF * 2, ARM * 2, CORNER),
  roundRect(CENTRE - ARM, CENTRE - HALF, ARM * 2, HALF * 2, CORNER),
];

const hex = (h) => h.slice(1).match(/../g).map((p) => parseInt(p, 16));
function mix([low, high], t) {
  const [a, b] = [hex(low), hex(high)];
  return '#FF' + a.map((v, i) => Math.round(v + (b[i] - v) * t).toString(16).padStart(2, '0')).join('').toUpperCase();
}

function gradient(start, end, from, to) {
  return `
        <aapt:attr name="android:fillColor">
            <gradient android:type="linear" android:startX="${f(CENTRE + from[0])}" android:startY="${f(CENTRE + from[1])}" android:endX="${f(CENTRE + to[0])}" android:endY="${f(CENTRE + to[1])}">
                <item android:offset="0" android:color="${start}" />
                <item android:offset="1" android:color="${end}" />
            </gradient>
        </aapt:attr>`;
}

function markPaths(colours) {
  const blades = PIECES.map((p) => `    <path android:pathData="${p.path}">${gradient(mix(colours, p.lit * 0.35), mix(colours, 0.35 + p.lit * 0.65), p.from, p.to)}
    </path>`);
  const plus = PLUS.map((d) => `    <path android:pathData="${d}">${gradient(mix(colours, 1), mix(colours, 0), [-HALF, -HALF], [HALF, HALF])}
    </path>`);
  return [...blades, ...plus].join('\n');
}

const vector = (body) => `<?xml version="1.0" encoding="utf-8"?>
<!-- Written by scripts/generate/launcher-icons.mjs from src/theme/colours.json. -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    xmlns:aapt="http://schemas.android.com/aapt"
    android:width="108dp"
    android:height="108dp"
    android:viewportWidth="108"
    android:viewportHeight="108">
${body}
</vector>
`;

const TILES = { dark: 'ic_launcher_tile', black: 'ic_launcher_tile_black' };
const TILE_PATH = roundRect(8, 8, 92, 92, 20);

// Every generated file goes first, so a colour that left the table leaves no
// drawable behind.
for (const dir of ['drawable', 'drawable-v26']) {
  for (const file of readdirSync(join(res, dir))) {
    if (/^ic_launcher_.*\.xml$/.test(file)) rmSync(join(res, dir, file));
  }
}
mkdirSync(join(res, 'drawable-v26'), { recursive: true });

writeFileSync(join(res, 'drawable/ic_launcher_mono.xml'), vector(
  [...PIECES.map((p) => p.path), ...PLUS].map((d) => `    <path android:fillColor="#FFFFFFFF" android:pathData="${d}" />`).join('\n'),
));

for (const [icon, colours] of Object.entries(table.icons)) {
  writeFileSync(join(res, `drawable/ic_launcher_mark_${icon}.xml`), vector(markPaths(colours)));
  for (const [tile, colour] of Object.entries(TILES)) {
    const name = `ic_launcher_${icon}${tile === 'black' ? '_black' : ''}`;
    writeFileSync(join(res, `drawable-v26/${name}.xml`), `<?xml version="1.0" encoding="utf-8"?>
<!-- Written by scripts/generate/launcher-icons.mjs from src/theme/colours.json. -->
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@color/${colour}" />
    <foreground android:drawable="@drawable/ic_launcher_mark_${icon}" />
    <monochrome android:drawable="@drawable/ic_launcher_mono" />
</adaptive-icon>
`);
    // Before Android 8 there is no adaptive icon: the tile is drawn in.
    writeFileSync(join(res, `drawable/${name}.xml`), vector(
      `    <path android:fillColor="@color/${colour}" android:pathData="${TILE_PATH}" />\n${markPaths(colours)}`,
    ));
  }
}

writeFileSync(join(res, 'values/ic_launcher_background.xml'), `<?xml version="1.0" encoding="utf-8"?>
<!-- Written by scripts/generate/launcher-icons.mjs from src/theme/colours.json. -->
<resources>
  <color name="ic_launcher_background">${table.tiles.dark}</color>
  <color name="${TILES.dark}">${table.tiles.dark}</color>
  <color name="${TILES.black}">${table.tiles.black}</color>
</resources>
`);

// One activity alias per icon, between markers in the manifest; the first is
// the one a fresh install starts with.
const manifestPath = join(res, '..', 'AndroidManifest.xml');
const manifest = readFileSync(manifestPath, 'utf8');
const START = '<!-- launcher-icons:start -->';
const END = '<!-- launcher-icons:end -->';
const first = manifest.indexOf(START) >= 0 ? manifest.indexOf(START) : manifest.indexOf('        <activity-alias');
const last = manifest.indexOf(END) >= 0
  ? manifest.indexOf(END) + END.length
  : manifest.lastIndexOf('</activity-alias>') + '</activity-alias>'.length;
if (first < 0 || last < first) throw new Error('No launcher aliases found in the manifest');
const title = (word) => word[0].toUpperCase() + word.slice(1);
const aliases = Object.keys(table.icons).flatMap((icon) => ['', '_black'].map((tile) => {
  const name = `Launcher${title(icon)}${tile ? 'Black' : ''}`;
  const enabled = icon === 'default' && !tile;
  return `        <activity-alias
            android:name="io.universaldownloader.app.${name}"
            android:enabled="${enabled}"
            android:exported="true"
            android:icon="@drawable/ic_launcher_${icon}${tile}"
            android:label="@string/app_name"
            android:targetActivity="io.universaldownloader.app.MainActivity">
            <intent-filter>
                <action android:name="android.intent.action.MAIN" />
                <category android:name="android.intent.category.LAUNCHER" />
                <category android:name="android.intent.category.LEANBACK_LAUNCHER" />
            </intent-filter>
        </activity-alias>`;
}));
const block = `${START}\n${aliases.join('\n\n')}\n        ${END}`;
const start = manifest.lastIndexOf('\n', first) + 1;
writeFileSync(manifestPath, manifest.slice(0, start) + '        ' + block + manifest.slice(last));

console.log(`${Object.keys(table.icons).length * 2} launcher icons and aliases written`);
