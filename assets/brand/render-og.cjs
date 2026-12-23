// Renders docs/og-image.png (1200 x 630), the link preview image for the launch site.
// Run with Node and sharp 0.34 installed. It reuses the logo, the Aurora surface and the light
// streaks from render.cjs. The tagline uses the Roboto font (assets/fonts), which must be installed.
const sharp = require('sharp');
const fs = require('node:fs');
process.chdir(__dirname);
const source = fs.readFileSync('lumen.svg','utf8');
const parts = source.slice(source.indexOf('<defs>'),source.lastIndexOf('</svg>'));
const W = 1200, H = 630, SCALE = 2;
const surface = `<defs>
  <radialGradient id="sky" cx=".23" cy="0" r=".92">
    <stop stop-color="#213976"/><stop offset=".62" stop-color="#101431"/><stop offset="1" stop-color="#090b1e"/>
  </radialGradient>
  <radialGradient id="glow" cx=".9" cy=".85" r=".68">
    <stop stop-color="#6533bd" stop-opacity=".51"/><stop offset="1" stop-color="#351062" stop-opacity="0"/>
  </radialGradient>
  <linearGradient id="light"><stop stop-color="#50dbff"/><stop offset=".5" stop-color="#558cff" stop-opacity=".07"/><stop offset="1" stop-color="#bf83ff"/></linearGradient>
  </defs>
  <rect width="${W}" height="${H}" fill="url(#sky)"/>
  <rect width="${W}" height="${H}" fill="url(#glow)"/>`;
const lights = `<g fill="none" stroke="url(#light)">${
  ['M-40 470 C260 600 700 400 1240 520','M-40 520 C360 520 360 640 840 540 S1140 520 1240 480','M-40 450 C440 500 540 560 1240 470'].map(d =>
    [120,76,50,34,22,13,7,3].map((w,i) => `<path d="${d}" stroke-width="${w}" opacity="${0.045+i*i*0.002}"/>`).join('')).join('')
}</g>`;
const tx = (W - 480 * SCALE) / 2, ty = 150;
const text = `<text x="600" y="400" text-anchor="middle" font-family="Roboto, sans-serif" font-weight="500" font-size="40" fill="#f5f6ff">Free, open source IPTV player</text>
<text x="600" y="456" text-anchor="middle" font-family="Roboto, sans-serif" font-size="30" fill="#aab0c5">for Android TV and Google TV</text>`;
const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">${surface}${lights}<g transform="translate(${tx} ${ty}) scale(${SCALE})">${parts}</g>${text}</svg>`;
sharp(Buffer.from(svg),{density:144}).resize(W).flatten({background:'#090b1e'}).png({compressionLevel:9}).toFile('../../docs/og-image.png').then(i => console.log(i));
