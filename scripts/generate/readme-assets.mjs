// Generates theme-aware SVG hero banners and platform download buttons for README.md,
// README.tr.md and .github/release-template.md.
//
// Run: node scripts/generate/readme-assets.mjs

import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const outDir = join(repo, 'docs', 'assets');
mkdirSync(outDir, { recursive: true });

// Keep geometry in sync with src/components/layout/Logo.tsx, scripts/generate/icon.py
// and scripts/extension/make-icons.mjs.
function apertureMark({ x, y, size, idPrefix }) {
  const BLADES = 8;
  const INNER_R = 0.3;
  const SEAM_W = 0.058;
  const PLUS_SPAN = 0.3;
  const PLUS_W = 0.1;
  const VIEW = 48;
  const CENTRE = 24;
  const RADIUS = (VIEW * 0.94) / 2;
  const STEP = (2 * Math.PI) / BLADES;
  const FIRST = -Math.PI / 2 + STEP;
  const LIGHT = (-125 * Math.PI) / 180;
  const EMBER = [255, 78, 44];
  const AMBER = [255, 168, 56];

  const dot = (a, b) => a[0] * b[0] + a[1] * b[1];
  const place = (p) => `${(CENTRE + p[0]).toFixed(2)} ${(CENTRE + p[1]).toFixed(2)}`;
  const col = (t) =>
    `rgb(${[0, 1, 2].map((i) => Math.round(EMBER[i] + (AMBER[i] - EMBER[i]) * t)).join(',')})`;
  const toRim = (pt, al) => {
    const b = dot(pt, al);
    const t = -b + Math.sqrt(b * b - dot(pt, pt) + RADIUS * RADIUS);
    return [pt[0] + al[0] * t, pt[1] + al[1] * t];
  };

  let defs = '';
  let paths = '';
  for (let i = 0; i < BLADES; i++) {
    const n = (k) => [Math.cos(FIRST + k * STEP), Math.sin(FIRST + k * STEP)];
    const al = (k) => [-Math.sin(FIRST + k * STEP), Math.cos(FIRST + k * STEP)];
    const d = RADIUS * 2;
    const ap = d * INNER_R * Math.cos(STEP / 2);
    const hs = (d * SEAM_W) / 2;
    const n1 = n(i);
    const n2 = n(i + 1);
    const c1 = ap - hs;
    const c2 = ap + hs;
    const det = n1[0] * n2[1] - n1[1] * n2[0];
    const tip = [(c1 * n2[1] - c2 * n1[1]) / det, (n1[0] * c2 - n2[0] * c1) / det];
    const near = toRim(tip, al(i));
    const far = toRim(tip, al(i + 1));
    const mid = Math.atan2(near[1] + far[1], near[0] + far[0]);
    const end = [RADIUS * Math.cos(mid), RADIUS * Math.sin(mid)];
    const lit = 0.5 + 0.5 * Math.cos(mid - LIGHT);

    defs += `<linearGradient id="${idPrefix}_b${i}" x1="${(CENTRE + tip[0]).toFixed(2)}" y1="${(CENTRE + tip[1]).toFixed(2)}" x2="${(CENTRE + end[0]).toFixed(2)}" y2="${(CENTRE + end[1]).toFixed(2)}" gradientUnits="userSpaceOnUse"><stop stop-color="${col(lit * 0.35)}"/><stop offset="1" stop-color="${col(0.35 + lit * 0.65)}"/></linearGradient>`;
    paths += `<path d="M${place(tip)}L${place(near)}A${RADIUS.toFixed(2)} ${RADIUS.toFixed(2)} 0 0 1 ${place(far)}Z" fill="url(#${idPrefix}_b${i})"/>`;
  }

  const PH = RADIUS * PLUS_SPAN;
  const PA = RADIUS * PLUS_W;
  const PC = PA * 0.42;
  defs += `<linearGradient id="${idPrefix}_p" x1="${(CENTRE - PH).toFixed(2)}" y1="${(CENTRE - PH).toFixed(2)}" x2="${(CENTRE + PH).toFixed(2)}" y2="${(CENTRE + PH).toFixed(2)}" gradientUnits="userSpaceOnUse"><stop stop-color="${col(1)}"/><stop offset="1" stop-color="${col(0)}"/></linearGradient>`;

  const scale = size / VIEW;
  return {
    defs,
    body: `<g transform="translate(${x} ${y}) scale(${scale.toFixed(4)})"><g>${paths}</g><g fill="url(#${idPrefix}_p)"><rect x="${(CENTRE - PH).toFixed(2)}" y="${(CENTRE - PA).toFixed(2)}" width="${(PH * 2).toFixed(2)}" height="${(PA * 2).toFixed(2)}" rx="${PC.toFixed(2)}"/><rect x="${(CENTRE - PA).toFixed(2)}" y="${(CENTRE - PH).toFixed(2)}" width="${(PA * 2).toFixed(2)}" height="${(PH * 2).toFixed(2)}" rx="${PC.toFixed(2)}"/></g></g>`,
  };
}

const FONT = "-apple-system, BlinkMacSystemFont, 'Segoe UI', Inter, Helvetica, Arial, sans-serif";

function heroSvg({ theme, lang }) {
  const dark = theme === 'dark';
  const tr = lang === 'tr';
  const bg = dark ? '#141211' : '#f7f5f2';
  const border = dark ? 'rgba(255,168,56,0.22)' : 'rgba(178,60,11,0.18)';
  const tileBg = dark ? '#1f1c1a' : '#ffffff';
  const tileBorder = dark ? 'rgba(255,255,255,0.09)' : 'rgba(70,40,20,0.1)';
  const titleColor = dark ? '#faf7f5' : '#1c1816';
  const subColor = dark ? '#b8b0aa' : '#5e5752';
  const strongColor = dark ? '#f5f2ef' : '#1c1816';
  const pillBg = dark ? 'rgba(255,255,255,0.055)' : 'rgba(70,40,20,0.055)';
  const pillBorder = dark ? 'rgba(255,255,255,0.1)' : 'rgba(70,40,20,0.12)';
  const pillText = dark ? '#d7d0ca' : '#4a433e';
  const glowOpacity = dark ? '0.22' : '0.14';

  const mark = apertureMark({ x: 406, y: 40, size: 48, idPrefix: `hero_${lang}_${theme}` });
  const lead = tr ? 'Bağlantıyı yapıştır, indir.' : 'Paste a link, download it.';
  const rest1 = tr
    ? 'YouTube, Spotify, TikTok, Instagram, X, Reddit ve daha fazlasından'
    : 'Video, sound, subtitles, lyrics and photos from YouTube, Spotify,';
  const rest2 = tr
    ? 'video, ses, altyazı, şarkı sözü ve fotoğraf.'
    : 'TikTok, Instagram, X, Reddit and many more.';

  const pills = tr
    ? ['Reklam yok', 'Hesap yok', 'Takip yok', 'GPL-3.0']
    : ['No ads', 'No account', 'No tracking', 'GPL-3.0'];

  const pillWidths = tr ? [94, 88, 86, 78] : [72, 96, 98, 78];
  const gap = 8;
  const totalW = pillWidths.reduce((a, b) => a + b, 0) + gap * (pills.length - 1);
  let px = (860 - totalW) / 2;
  const pillNodes = pills
    .map((label, i) => {
      const w = pillWidths[i];
      const node = `<g transform="translate(${px.toFixed(1)} 214)">
        <rect width="${w}" height="24" rx="12" fill="${pillBg}" stroke="${pillBorder}"/>
        <text x="${(w / 2).toFixed(1)}" y="15.8" text-anchor="middle" font-family="${FONT}" font-size="11.5" font-weight="600" fill="${pillText}">${label}</text>
      </g>`;
      px += w + gap;
      return node;
    })
    .join('\n  ');

  return `<svg xmlns="http://www.w3.org/2000/svg" width="860" height="266" viewBox="0 0 860 266" fill="none">
  <defs>
    ${mark.defs}
    <radialGradient id="glow_${lang}_${theme}" cx="50%" cy="0%" r="85%">
      <stop offset="0%" stop-color="#ff7a3d" stop-opacity="${glowOpacity}"/>
      <stop offset="55%" stop-color="#ff4e2c" stop-opacity="0.03"/>
      <stop offset="100%" stop-color="#ff4e2c" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="plus_${lang}_${theme}" x1="0%" y1="0%" x2="100%" y2="100%">
      <stop offset="0%" stop-color="#ffa838"/>
      <stop offset="100%" stop-color="#ff4e2c"/>
    </linearGradient>
  </defs>
  <rect x="1" y="1" width="858" height="264" rx="18" fill="${bg}" stroke="${border}"/>
  <rect x="1" y="1" width="858" height="264" rx="18" fill="url(#glow_${lang}_${theme})"/>
  <rect x="394" y="28" width="72" height="72" rx="20" fill="${tileBg}" stroke="${tileBorder}"/>
  ${mark.body}
  <text x="430" y="140" text-anchor="middle" font-family="${FONT}" font-size="30" font-weight="800" letter-spacing="-0.6" fill="${titleColor}">Universal Media Downloader<tspan fill="url(#plus_${lang}_${theme})">+</tspan></text>
  <text x="430" y="170" text-anchor="middle" font-family="${FONT}" font-size="14.5" fill="${subColor}"><tspan font-weight="600" fill="${strongColor}">${lead}</tspan> ${rest1}</text>
  <text x="430" y="191" text-anchor="middle" font-family="${FONT}" font-size="14.5" fill="${subColor}">${rest2}</text>
  ${pillNodes}
</svg>
`;
}

const ICONS = {
  windows: `<path d="M2 3h9v9H2V3zm11 0h9v9h-9V3zM2 13h9v9H2v-9zm11 0h9v9h-9v-9z" fill="#38a3ff"/>`,
  android: `<path d="M17.6 9.48l1.84-3.18c.16-.31.04-.69-.26-.85-.29-.15-.65-.06-.83.22l-1.88 3.24a11.46 11.46 0 0 0-8.94 0L5.65 5.67c-.19-.28-.54-.37-.83-.22-.3.16-.42.54-.26.85l1.84 3.18C4.06 10.92 2.5 13.3 2.2 16h19.6c-.3-2.7-1.86-5.08-4.2-6.52zM7 13.5a1 1 0 1 1 0-2 1 1 0 0 1 0 2zm10 0a1 1 0 1 1 0-2 1 1 0 0 1 0 2z" fill="#3ddc84"/>`,
  arch: `<path d="M12 2L3.5 21c2.4-1.1 4.6-1.8 6.8-2.1-.2-.9-.3-1.8-.1-2.8.3-1.4 1.2-2.2 2.1-2.1 1 .1 1.6 1.1 1.6 2.5 0 .8-.1 1.6-.3 2.4 2.2.3 4.5 1 6.9 2.1L12 2z" fill="#1793d1"/>`,
  extension: `<g fill="none" stroke="#ff7a3d" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M3.6 9h16.8M3.6 15h16.8M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"/></g>`,
};

function buttonSvg({ id, title, subtitle, theme, primary = false }) {
  const dark = theme === 'dark';
  const bg = primary
    ? dark
      ? '#261a14'
      : '#fff5ee'
    : dark
      ? '#1d1a18'
      : '#f7f5f2';
  const border = primary
    ? dark
      ? 'rgba(255,122,61,0.48)'
      : 'rgba(196,76,12,0.35)'
    : dark
      ? 'rgba(255,255,255,0.1)'
      : 'rgba(70,40,20,0.14)';
  const iconBg = dark ? '#141211' : '#ffffff';
  const iconBorder = dark ? 'rgba(255,255,255,0.08)' : 'rgba(70,40,20,0.09)';
  const titleColor = dark ? '#f5f2ef' : '#1c1816';
  const subColor = dark ? '#a39a93' : '#5e5752';

  return `<svg xmlns="http://www.w3.org/2000/svg" width="204" height="58" viewBox="0 0 204 58" fill="none">
  <rect x="0.75" y="0.75" width="202.5" height="56.5" rx="11" fill="${bg}" stroke="${border}" stroke-width="1.2"/>
  <rect x="11" y="12" width="34" height="34" rx="8.5" fill="${iconBg}" stroke="${iconBorder}"/>
  <g transform="translate(18.5 19.5) scale(0.79)">${ICONS[id]}</g>
  <text x="55" y="27" font-family="${FONT}" font-size="13.5" font-weight="700" fill="${titleColor}">${title}</text>
  <text x="55" y="43" font-family="${FONT}" font-size="11" font-weight="500" fill="${subColor}">${subtitle}</text>
</svg>
`;
}

for (const theme of ['dark', 'light']) {
  writeFileSync(join(outDir, `hero-${theme}.svg`), heroSvg({ theme, lang: 'en' }));
  writeFileSync(join(outDir, `hero-tr-${theme}.svg`), heroSvg({ theme, lang: 'tr' }));

  const buttonsEn = [
    { id: 'windows', title: 'Windows', subtitle: '10 / 11 · x64 Setup', primary: true },
    { id: 'android', title: 'Android', subtitle: '7.0+ · ARM64 APK' },
    { id: 'arch', title: 'Arch Linux', subtitle: '.pkg.tar.zst' },
    { id: 'extension', title: 'Extension', subtitle: 'Firefox · Chromium' },
  ];
  for (const btn of buttonsEn) {
    writeFileSync(join(outDir, `dl-${btn.id}-${theme}.svg`), buttonSvg({ ...btn, theme }));
  }

  const buttonsTr = [
    { id: 'windows', title: 'Windows', subtitle: '10 / 11 · x64 Kurulum', primary: true },
    { id: 'android', title: 'Android', subtitle: '7.0+ · ARM64 APK' },
    { id: 'arch', title: 'Arch Linux', subtitle: '.pkg.tar.zst' },
    { id: 'extension', title: 'Eklenti', subtitle: 'Firefox · Chromium' },
  ];
  for (const btn of buttonsTr) {
    writeFileSync(join(outDir, `dl-${btn.id}-tr-${theme}.svg`), buttonSvg({ ...btn, theme }));
  }
}

console.log('Generated SVG assets in docs/assets/');
