# ADR-0112 — Modding API 1.9: inline glyphs

Status: accepted (2026-12-16)

## Context

AZ Launcher's client draws emoji in chat and in every other text: a standard
Unicode emoji sequence preceded by the private-use character U+EEEE is drawn
as a colour image the height of a line (`"\u{EEEE}😀"`); the sequence alone is
plain text. A server that targets that client sends such text, and players of
that client send it to each other. Umicraft draws text from the 1.8 bitmap font
only: an R8 coverage atlas, one glyph per `char`, so it can neither draw a
colour image in a line nor treat a sequence of several characters as one
glyph.

The images and the list of sequences belong to that launcher and to the player
who has it: they cannot be part of Umicraft. A mod that reads them from the
player's own copy needs a way to hand them to the text renderer.

## Decision

API **1.9**, append-only as in ADR-0087. The exact types are frozen in
`docs/tasks/api-1.9/README.md`. One host function after `world_env`, callable
from **any thread**:

- `glyph_set(me, set)`: the mod's **inline glyph set**, replacing the one it set
  before; a null `set` removes it. A set is:
  - a **marker**, a private-use character (U+E000–U+F8FF or
    U+100000–U+10FFFD) that introduces a glyph in text;
  - **images**, one to four RGBA atlases of the same glyphs at different sizes,
    each a grid of square cells of `cell` pixels counted row by row, the glyph
    `glyph` pixels wide in the top left of its cell;
  - **glyphs**, each a sequence (1 to 64 bytes of UTF-8) and the cell that draws
    it, the same cell in every image;
  - the **metrics**, in text units (the font's pixels at scale 1): the side the
    glyph is drawn at, the pen advance, and the offset of the glyph from the pen
    position and the top of the line.

  The host copies everything during the call.

Where text drawn with the game font holds the marker followed by one of the
set's sequences, the longest one, both are drawn as that glyph. U+FE0F
(emoji presentation) is ignored in matching and taken with the glyph. A marker
followed by no known sequence is left as text.

### How the text renderer does it

The text layout replaces each marker and sequence by one internal character of
plane 15 (U+F0000 + n, private use and not accepted as a marker or in a
sequence), which the game font measures with the set's advance and the UI pass
draws from the set's image. Every width, wrap, caret position and centring
computed character by character therefore counts a glyph as one character, and
none of that code changes. Substituting is idempotent, so text is substituted
where it is measured and again where it is drawn. A plane 15 character that
comes in text is drawn as the glyph it stands for: it shows nothing the marker
could not.

### Rules

- One set per mod. Sets of enabled mods only, in load order; a later mod's set
  wins a marker. At most four sets are used (16 384 glyphs each): those of the
  first four enabled mods in load order.
- Kept until changed or the client exits: unlike the looks (ADR-0110), a set
  does not belong to a server session.
- No permission: it changes how text is drawn, not what the world or the server
  sees, and it applies to marked text only. Not held off by server-compatible
  mode.
- Callable during `init`, so a mod can give its set before the first frame. `DENIED`
  once the mod has failed; `INVALID_ARGUMENT` for a bad marker,
  sequence, cell, image or metric, or more than 96 MiB of pixels in all.
- Drawn on screens, the HUD, chat, the tab list, the scoreboard, titles and
  name tags; not on signs and books.
- A glyph is drawn without a shadow and is not tinted by the text colour; it
  follows the text's opacity. The renderer picks the smallest image whose
  glyph is at least as large as the glyph on screen, else the largest, and
  samples it with linear filtering.

## Consequences

- The PLSP mod gives AZ's emoji to Umicraft without any of AZ's files in either
  repository.
- Text with emoji wraps and centres as AZ's does, since the glyph has a width.
- Up to four more RGBA textures on the GPU while a set is in use (about 48 MiB
  for AZ's 16, 24 and 32 pixel atlases).
- The chat input still edits characters: a glyph in the line being typed is
  several characters for the caret. Drawing glyphs in the input and a picker
  are left to a later API.
- One more `UmiHost` size assertion and three new structs.
