// Run with Node and sharp 0.34 installed. Android builds consume the committed PNGs.
const sharp = require('sharp');
const fs = require('node:fs');
process.chdir(__dirname);
const source = fs.readFileSync('lumen.svg','utf8');
const parts = source.slice(source.indexOf('<defs>'),source.lastIndexOf('</svg>'));
const mark = parts.slice(0,parts.indexOf('<g id="wordmark"'));
const svg = (w,h,content) => `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">${content}</svg>`;
const surface = (w,h,r) => `<defs>
  <radialGradient id="sky" cx=".23" cy="0" r=".92">
    <stop stop-color="#213976"/><stop offset=".62" stop-color="#101431"/><stop offset="1" stop-color="#090b1e"/>
  </radialGradient>
  <radialGradient id="glow" cx=".9" cy=".85" r=".68">
    <stop stop-color="#6533bd" stop-opacity=".51"/><stop offset="1" stop-color="#351062" stop-opacity="0"/>
  </radialGradient>
  </defs>
  <rect width="${w}" height="${h}" rx="${r}" fill="url(#sky)"/>
  <rect width="${w}" height="${h}" rx="${r}" fill="url(#glow)"/>`;
const icon = svg(128,128,surface(128,128,30)+'<g transform="translate(12 14)">'+mark+'</g>');
// The TV banner echoes the launch animation, with the centre clear for lettering.
const lights = `<defs>
  <linearGradient id="light"><stop stop-color="#50dbff"/><stop offset=".5" stop-color="#558cff" stop-opacity=".07"/><stop offset="1" stop-color="#bf83ff"/></linearGradient>
  </defs>
  <g fill="none" stroke="url(#light)">
    ${['M-12 116 C61 169 172 94 332 135','M-12 138 C89 140 89 202 212 147 S302 138 332 121','M-12 112 C105 130 125 150 332 115'].map(d =>
      [44,28,18,12,8,5,3,1.5].map((w,i) => `<path d="${d}" stroke-width="${w}" opacity="${0.045+i*i*0.002}"/>`).join('')).join('')}
  </g>`;
const banner = svg(320,180, surface(320,180,0)+lights+'<g transform="translate(26 62) scale(.56)">'+parts+'</g>');
const png = (src,width,file) => sharp(Buffer.from(src),{density:288}).resize(width).png().toFile(file);
(async()=>{
  await png(svg(480,100,parts),1440,'lumen.png');
  for (const [density,scale] of [['xhdpi',1],['xxxhdpi',2]]) {
    const res = '../../android/res';
    for (const type of ['mipmap','drawable']) {
      fs.mkdirSync(`${res}/${type}-${density}`, {recursive:true});
    }
    await png(icon,96*scale,`${res}/mipmap-${density}/ic_launcher.png`);
    await png(banner,320*scale,`${res}/drawable-${density}/banner.png`);
  }
})();
