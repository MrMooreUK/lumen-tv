// Renders banner.png, the README header, from lumen.svg. Run with Node and sharp 0.34 installed.
// It reuses the logo, the Aurora surface and the light streaks from render.cjs, so the banner stays
// readable on both light and dark GitHub themes. It does not touch any other brand file.
const sharp = require('sharp');
const fs = require('node:fs');
process.chdir(__dirname);
const source = fs.readFileSync('lumen.svg','utf8');
const parts = source.slice(source.indexOf('<defs>'),source.lastIndexOf('</svg>'));
const W = 1280, H = 320, SCALE = 2.4;
const surface = `<defs>
  <radialGradient id="sky" cx=".23" cy="0" r=".92">
    <stop stop-color="#213976"/><stop offset=".62" stop-color="#101431"/><stop offset="1" stop-color="#090b1e"/>
  </radialGradient>
  <radialGradient id="glow" cx=".9" cy=".85" r=".68">
    <stop stop-color="#6533bd" stop-opacity=".51"/><stop offset="1" stop-color="#351062" stop-opacity="0"/>
  </radialGradient>
  <linearGradient id="light"><stop stop-color="#50dbff"/><stop offset=".5" stop-color="#558cff" stop-opacity=".07"/><stop offset="1" stop-color="#bf83ff"/></linearGradient>
  </defs>
  <rect width="${W}" height="${H}" rx="28" fill="url(#sky)"/>
  <rect width="${W}" height="${H}" rx="28" fill="url(#glow)"/>`;
const lights = `<g fill="none" stroke="url(#light)">${
  ['M-40 232 C240 340 660 190 1320 270','M-40 276 C340 280 340 404 820 294 S1180 276 1320 242','M-40 224 C420 260 500 300 1320 230'].map(d =>
    [110,70,45,30,20,12,7,3].map((w,i) => `<path d="${d}" stroke-width="${w}" opacity="${0.045+i*i*0.002}"/>`).join('')).join('')
}</g>`;
const tx = (W - 480 * SCALE) / 2, ty = (H - 100 * SCALE) / 2;
const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">${surface}${lights}<g transform="translate(${tx} ${ty}) scale(${SCALE})">${parts}</g></svg>`;
sharp(Buffer.from(svg),{density:144}).resize(W).png().toFile('banner.png').then(i => console.log(i));
