# ADR-0113 — Modding API 1.10: name tag frames

Status: accepted (2026-12-16)

## Context

AZ Launcher's client draws a name tag with a *rarity* inside a decorated frame:
corner marks and an ornament above and below the tag, drawn from a greyscale
image tinted with the rarity's colour (ultimate cycles through the colours).
The PLSP protocol sends the rarity of each tag. API 1.7 (ADR-0110) can only
draw a one-pixel frame of one colour around a tag.

The images belong to the launcher and to the player who has it: they cannot be
part of Umicraft. A mod that reads them from the player's own copy needs a way
to give them to the tag renderer and to say which tag uses which.

## Decision

API **1.10**, append-only as in ADR-0087. The exact types are frozen in
`docs/tasks/api-1.10/README.md`.

### Frame images

One host function after `glyph_set`, callable from **any thread**, also during
`init`:

- `tag_frames(me, frames, count)`: the mod's **frame images**, replacing the ones
  it gave before; `count` 0 removes them. At most 8. The host copies everything
  during the call. Each frame is:
  - an RGBA image, at most 512 pixels a side;
  - how it is cut: a **left** and a **right** column of fixed width and the
    **centre** between them, a **top** band and the **bottom** below it, so six
    pieces;
  - a **scale**, tag units (the font's pixels at the tag's scale) per image
    pixel, in `(0, 4]`;
  - four **anchors**, in image pixels: the image column laid on the left edge of
    the tag's box, the row laid on its top edge, the column laid on its right
    edge and the row laid on its bottom edge;
  - an optional **outline** (added 2026-12-28, before 1.10 was released): a
    rectangle of one-unit lines, its outside 1 to 16 tag units from the box, with
    an opacity for the top and one for the bottom line; the sides fade between
    them. 0 draws none.

  The left pieces follow the box's left edge, the right pieces its right edge,
  and the centre pieces stay centred on the box; the top pieces follow its top
  edge and the bottom pieces its bottom edge. No piece is stretched: a wide tag
  moves the corners apart, a narrow one lets the pieces overlap. The outline is
  what joins them: it stretches with the tag, takes the frame's tint and lies
  under the image, and the tag's background grows to the inside of its lines.

### Tag looks

`UmiTagLook` grows by two fields, read only from a mod whose struct is that
large (a 1.7 to 1.9 mod's smaller struct keeps the one-pixel frame):

- `frame_image`: 0 for none, `n` for the mod's frame `n - 1`, which must exist
  when the look is set;
- `frame_flags`: `UMI_TAG_FRAME_CHROMATIC` cycles the tint through the hues,
  once every three seconds, instead of `frame_color`'s RGB.

With an image, `frame_color` tints it (multiplied, its alpha the frame's
opacity; a `frame_color` of alpha 0 leaves it untinted) and the one-pixel frame
is not drawn. A look holds the frame as it was
when the look was set: giving new frames later changes the tags whose looks are
set afterwards.

### Rules

- Needs nothing more than the looks do: `tag_frames` itself needs no
  permission (it draws nothing by itself), the looks that use the frames need
  `appearance` and are held off by server-compatible mode with it.
- `DENIED` once the mod has failed; `INVALID_ARGUMENT` for more than 8 frames, a
  bad image size, cut, scale, anchor or outline, or a look naming a frame the mod does
  not have.
- The frame is drawn over the tag's box and under its text, with the box, so
  it shows through walls as the box does. Images are sampled without
  filtering, as the font is.

## Consequences

- The PLSP mod draws AZ's rarity frames without any of AZ's files in either
  repository.
- The renderer keeps one small RGBA texture per frame in use.
- `UmiTagLook` becomes the first look struct read at two sizes; the host keeps
  the 1.7 size as a constant.
- One more `UmiHost` size assertion and one new struct.
