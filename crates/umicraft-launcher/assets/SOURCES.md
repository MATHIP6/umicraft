# Umicraft launcher — asset sources

Every file in this directory is embedded into `umicraft-launcher` with
`include_bytes!` (`src/app/assets.rs`). Binary files are also listed in the
`assets-guard` allowlist of `.github/workflows/ci.yml`. The design they follow is
`docs/tasks/launcher/design-implementation.md`.

| File | Author | License | Notes |
|---|---|---|---|
| `umicraft-mark.svg` | Umicraft project owner | MIT OR Apache-2.0 | The owner's logo (`icon/logo.svg`), white on transparent. Only the `viewBox` was changed, from `0 0 1272 1272` to the drawing's bounds `138 188 995 895` (measured with ImageMagick `-trim`, 1 px margin), so that its width is the logo's width. |
| `app-icon.svg` | Umicraft project owner | MIT OR Apache-2.0 | The application icon: `umicraft-mark.svg` (white, 74 % of the width, centred) on a 1024 px tile of `#7C3AED` with 224 px corners. |
| `app-icon.png`, `app-icon.ico` | Umicraft project owner | MIT OR Apache-2.0 | `app-icon.svg` rasterized with `rsvg-convert`: 256 px for the PNG (window icon), 16, 20, 24, 32, 40, 48, 64 and 256 px PNG entries for the ICO (Windows executable, `build.rs`). Regenerate both when the SVG changes. |
| `icons/*.svg` | Umicraft contributors | MIT OR Apache-2.0 | Original 16x16 stroke icons from the launcher design, white, tinted in code. |
| `fonts/Inter-Regular.ttf` | The Inter Project Authors | SIL OFL 1.1 (`fonts/OFL.txt`) | Inter 4.1, `extras/ttf`, from the official release archive `Inter-4.1.zip` (sha256 `9883fdd4…756b11e`). The SemiBold weight is the client pack's (`umicraft_assets::client_pack::brand_font_ttf`), from the same archive. |
