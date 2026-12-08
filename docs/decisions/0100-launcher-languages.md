# ADR-0100: Launcher languages (English and French)

Status: accepted (2026-11-28)
Deciders: project owner
Related: ADR-0099 (launcher), `docs/launcher.md` (Window)

## Context

The owner asked for a multi-language launcher with English and French. The
launcher design (`docs/tasks/launcher/design-implementation.md`) has no
settings, so there is no room for a language menu, and the client already has
its own language option (`[language] code` in `options.toml`, `fr_FR` style).

## Decision

* **Catalogue in code.** `umicraft_launcher::i18n`: fixed texts are a `Text`
  enum matched per `Language`, the texts with values are methods of
  `Language`. A text missing in one language is a compile error, not a blank
  label at run time. Two languages do not justify a file format and a loader.
* **Choice at start, no menu.** `--lang en|fr`, else the game's language read
  from the client's `options.toml` (the launcher and the game then agree, and
  changing it in the game changes the launcher at its next start), else the
  system locale (`sys-locale`, MIT OR Apache-2.0), else English. A missing or
  unreadable file, or a language the launcher lacks (`de_DE`), passes to the
  next source.
* **Typed worker messages.** The worker sends `Warning` and `Failure` values,
  not sentences; the window words them. The technical reason they carry (a
  network or file error from the libraries) stays in English.
* **French typography.** A no-break space before `:` and `;`, a decimal comma,
  `Mo` for megabytes. Inter has every glyph; the `egui_kittest` tests lay out
  every state in both languages and fail on a missing glyph.

## Alternatives

* A language menu in the window: against the design's "no settings", and the
  game's option already says what the player wants.
* `.lang` or Fluent files: a loader and run-time misses for two languages.

## Consequences

* A new language is a `Language` variant plus one arm per text, which the
  compiler lists.
* Error reasons are not translated.
