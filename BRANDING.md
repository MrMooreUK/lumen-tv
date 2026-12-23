# Lumen TV branding

This file describes the existing Lumen TV identity. It does not define a new one. Do not change these assets in an unrelated PR.

## The mark

A play symbol built from three folds: a vertical cyan-to-blue stem, a long blue-to-violet beam, and a short pink-violet tip. The wordmark is **Lumen** in white with a **TV** badge. The wordmark is outlined, so rendering needs no installed fonts.

## Palette

| Use | Colours |
|---|---|
| Stem | `#bbfff5`, `#54f6ee`, `#38c9ff`, `#2568ed` |
| Beam | `#32ddff`, `#5588ff`, `#805bff`, `#522ac0` |
| Tip | `#fde0ff`, `#e195ff`, `#9262ff` |
| Aurora surface | `#213976`, `#101431`, `#090b1e`, with a violet glow `#6533bd` |
| Launch site | background `#0a0c11`, panel `#111521`, text `#f5f6ff`, muted `#aab0c5`, accent mint `#a3ffe2` |

## Files

| File | What it is |
|---|---|
| `assets/brand/lumen.svg` | Master logo: mark, wordmark and TV badge. The wordmark is white, so use it on dark backgrounds. |
| `assets/brand/lumen.png` | Render of the logo, 1440 px wide, transparent background, white wordmark. |
| `assets/brand/banner.png` | README header, 1280 × 320. The logo on the Aurora surface with light streaks, so it reads on both light and dark GitHub themes. |
| `docs/og-image.png` | Link preview image for the launch site, 1200 × 630. The logo and a short tagline on the Aurora surface. |
| `assets/brand/render.cjs` | Renders `lumen.png` and the Android launcher icons and TV banners in `android/res/`. |
| `assets/brand/render-banner.cjs` | Renders `banner.png` from `lumen.svg`. |
| `assets/brand/render-og.cjs` | Renders `docs/og-image.png`. Needs the Roboto font installed for the tagline. |
| `assets/brand/phone.css` | Styles for the phone page that adds playlists. |
| `assets/fonts/` | Roboto, used by the app. Licence in `LICENSE-Roboto.txt`. |
| `docs/mark.svg` | Square mark used as the launch site logo and favicon. |
| `docs/aurora.svg` | Illustration used by the launch site. |
| `android/res/` | Launcher icons (96 and 192 px) and TV banners (320 × 180 and 640 × 360). |

## Rendering

The render scripts need Node and [sharp](https://sharp.pixelplumbing.com/) 0.34. Android builds use the committed PNGs and never run them.

```sh
npm install sharp@0.34
node assets/brand/render.cjs          # lumen.png and android/res icons and banners
node assets/brand/render-banner.cjs   # banner.png
node assets/brand/render-og.cjs       # docs/og-image.png
```

`render.cjs` reads `lumen.svg`, splits it into the mark and the wordmark, and draws the launcher icon (mark on the Aurora surface) and the TV banner (mark on the surface with light streaks). `render-banner.cjs` reuses the same surface and streaks around the full logo. Both write next to the scripts or into `android/res/`, so check `git status` after running them.

## Rules

- Use the mark and wordmark as drawn. Do not recolour, stretch or add effects.
- Keep clear space around the logo of at least the height of the TV badge.
- Use `banner.png` or `lumen.svg` on dark backgrounds. On a light background, place the logo on the Aurora surface as the banner does.
