# API 1.9: inline glyphs

Status: **in progress** (2026-12-16). Design: ADR-0112.

| Phase | What | Status |
|---|---|---|
| 1.9.1 | ADR, plan, ABI (`glyph_set`, three structs), header, layout tests | done |
| 1.9.2 | Host: validation, per-mod set, merged glyph table | done |
| 1.9.3 | UI: substitution into plane 15, the font measures a glyph | done |
| 1.9.4 | Renderer: glyph textures, UI pass and name tags draw glyphs | done |
| 1.9.5 | Client: sets of the enabled mods reach the font and the renderer | done |
| 1.9.6 | `umicraft-modapi` `Glyphs` handle, docs, template | |

## Frozen interface

Appended to `UmiHost` after `world_env`:

```c
UmiStatus (*glyph_set)(UmiModHandle me, const UmiGlyphSet *set);
```

```c
typedef struct UmiGlyphImage {
  const uint8_t *rgba;  /* width * height * 4 bytes, straight alpha */
  uint32_t width, height;
  uint32_t cell;        /* side of a grid cell, pixels */
  uint32_t glyph;       /* side of the glyph in the top left of its cell */
} UmiGlyphImage;        /* 24 bytes */

typedef struct UmiGlyph {
  UmiStr sequence;      /* 1 to 64 bytes of UTF-8 */
  uint32_t cell;
} UmiGlyph;             /* 24 bytes */

typedef struct UmiGlyphSet {
  uint32_t size;        /* sizeof(UmiGlyphSet) */
  uint32_t marker;
  const UmiGlyphImage *images;
  const UmiGlyph *glyphs;
  uint32_t image_count, glyph_count;
  float glyph_size, advance;
  float offset[2];
} UmiGlyphSet;          /* 48 bytes */
```

Limits: `UMI_GLYPH_MAX_IMAGES` 4, `UMI_GLYPH_MAX_GLYPHS` 16 384,
`UMI_GLYPH_MAX_SEQUENCE_BYTES` 64, `UMI_GLYPH_MAX_IMAGE_SIDE` 8192,
`UMI_GLYPH_MAX_PIXEL_BYTES` 96 MiB. The marker is U+E000–U+F8FF or
U+100000–U+10FFFD. A sequence holds no control character, no marker and no
plane 15 character. `0 < glyph_size <= 64`, `0 <= advance <= 64`, each offset
within 16. Every glyph's cell must exist in every image.
