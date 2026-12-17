# Inline glyphs

API 1.9 (ADR-0112). A mod gives the text renderer a set of colour glyphs. Wherever
the game font draws text (screens, HUD, chat, tab list, scoreboard, titles, name
tags; not signs or books), the mod's **marker** followed by one of its
**sequences** is drawn as that glyph. A marker followed by no known sequence is
left as text, and a sequence without the marker is plain text.

`glyph_set(me, set)` gives the set and replaces the one the mod gave before; a null
`set` removes it. It can be called from any thread, already during `init`, and the
host copies everything during the call. A set lasts until it is replaced or the
client exits: it does not belong to a server session. No permission is needed.

## The set

| Field | Rule |
|---|---|
| `marker` | a private-use character: U+E000–U+F8FF or U+100000–U+10FFFD |
| `images` | 1 to 4 RGBA atlases of the same glyphs at different sizes, each at most 8192 pixels a side, 96 MiB in all |
| `glyphs` | 1 to 16 384 sequences (1 to 64 bytes of UTF-8, no control character, no marker, no plane 15 character) and their cell |
| `glyph_size` | side the glyph is drawn at, in text units, `0 < size <= 64` |
| `advance` | how far the pen moves past a glyph, `0..=64` |
| `offset` | offset of the glyph from the pen position and the top of the line, each within 16 |

An image is a grid of square cells of `cell` pixels, counted row by row from the top
left; the glyph is `glyph` pixels wide in the top left of its cell. Every glyph's cell
must exist in every image. Text units are the game font's pixels at scale 1: a line
is 9 high and a letter about 6 wide.

Where several sequences match, the longest wins. U+FE0F (emoji presentation) is
optional in the text and taken along with the glyph.

## How it is drawn

- In the glyph's own colours, whatever the text colour, with the text's opacity.
- Without a shadow, and not on turned text (the title screen splash).
- From the smallest image whose glyph is at least as large as the glyph on screen,
  else the largest, with linear filtering.
- Widths, wraps and centring count a glyph as one character `advance` wide.
- The chat input edits characters: in the line being typed, a glyph is still its
  marker and sequence.

Sets of enabled mods only. A later mod in load order wins a marker; at most four sets
are used, those of the first four enabled mods. The renderer keeps the images on the
GPU while a set is in use.

## Rust

```rust
let pixels: Vec<u8> = load_atlas(); // 1024 × 2048 RGBA, 16-pixel cells
cx.glyphs().set(&GlyphSet {
    marker: '\u{EEEE}',
    images: &[GlyphImage { rgba: &pixels, width: 1024, height: 2048, cell: 16, glyph: 16 }],
    glyphs: &[("😀", 0), ("👋", 1)],
    glyph_size: 8.0,
    advance: 9.0,
    offset: [0.0, 0.0],
})?;
// Then "\u{EEEE}😀" in any text is drawn as cell 0.
```

An image whose `rgba` is not `width * height * 4` bytes is refused before the host
reads it.
