# API 1.10: name tag frames

Status: **done** (2026-12-16). Design: ADR-0113.

| Phase | What | Status |
|---|---|---|
| 1.10.1 | ADR, plan, ABI (`tag_frames`, `UmiTagFrame`, `UmiTagLook` tail), header, layout tests | done |
| 1.10.2 | Host: validation, per-mod frames, looks hold their frame | done |
| 1.10.3 | UI and renderer: `DrawCommand::Texture`, textures by key, UI pass and name tags | done |
| 1.10.4 | Client: tags draw their frame, chromatic tint, frames reach the renderer | done |
| 1.10.5 | `umicraft-modapi`: `Looks::tag_frames`, `TagLook` frame fields, docs, template | done |
| 1.10.6 | Outline of a frame: ABI, host, Rust API, client, docs (2026-12-28) | done |

## Frozen interface

Appended to `UmiHost` after `glyph_set`:

```c
UmiStatus (*tag_frames)(UmiModHandle me, const UmiTagFrame *frames, uint32_t count);
```

```c
typedef struct UmiTagFrame {
  const uint8_t *rgba;      /* width * height * 4 bytes, straight alpha */
  uint32_t width, height;   /* 1 to 512 */
  uint32_t left, right;     /* widths of the left and right columns */
  uint32_t top;             /* height of the top band; the bottom band is the rest */
  float scale;              /* tag units per image pixel, (0, 4] */
  float anchor[4];          /* left, top, right, bottom, in image pixels */
  float outline;            /* 0 none, else tag units from the box, 1 to 16 */
  float outline_opacity[2]; /* top and bottom lines, 0 to 1 */
} UmiTagFrame;              /* 64 bytes */
```

`UmiTagLook` gains, after `pointed`:

```c
  uint32_t frame_image;     /* 0 none, n = the mod's frame n - 1 */
  uint32_t frame_flags;     /* UMI_TAG_FRAME_CHROMATIC = 1 */
```

growing it from 88 bytes (`UMI_TAG_LOOK_SIZE_1_7`) to 96. Limits:
`UMI_TAG_FRAMES_MAX` 8, `UMI_TAG_FRAME_MAX_SIDE` 512, `left + right <= width`,
`top <= height`, each anchor finite and within 1024, `outline` 0 or 1 to 16.
