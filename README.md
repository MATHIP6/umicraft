<div align="center">

<img src="docs/assets/logo.png" width="96" alt="Umicraft logo">

# Umicraft

An independent Rust client for Minecraft: Java Edition 1.8.x servers
(protocol 47).

[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#license)
[![Discord](https://img.shields.io/badge/chat-Discord-5865F2?logo=discord&logoColor=white)](https://discord.gg/7EwBaNDag2)

[Status](#status) · [Workspace](#workspace) · [Getting started](#getting-started) ·
[Development](#development) · [Contributing](#contributing) ·
[Documentation](#documentation)

</div>

> [!NOTE]
> Umicraft is not affiliated with Mojang Studios or Microsoft.

> [!IMPORTANT]
> **Work in progress.** Umicraft is under active development and is not ready
> for everyday play. Expect missing features, bugs and breaking changes.

> [!WARNING]
> **Anti-cheat.** Umicraft is not the vanilla client. Its packets, timings and
> movement are as close to vanilla as we can make them, but the match is not
> perfect yet, so server anti-cheats can still flag it, kick you or ban you.
> **Do not connect to large public servers.** Use it on your own server or on
> servers where you have permission, and at your own risk.

## Status

The project follows [`ROADMAP.md`](ROADMAP.md), whose goal is parity with the
vanilla 1.8.8 client. The parity phases P0 to P12 are code complete. What
remains is mostly checking them against vanilla, in a real window and on real
servers: no row of [`docs/parity.md`](docs/parity.md) is signed off yet.

**Already working**

- [x] Offline-mode login, and online-mode login with a launcher session or a
      Microsoft account
- [x] Chunks, real 1.8 block models, smooth lighting, sky, weather, fog and
      translucent blocks
- [x] Player simulation, block breaking and placing, vehicles
- [x] Items and inventory: item models, tooltips, every container screen and the
      creative inventory
- [x] Entities: every 1.8 mob, object and vehicle, with skins, capes and name
      tags
- [x] Combat: attack, knockback, critical hits, bow, death and respawn
- [x] Particles and screen overlays
- [x] HUD: hotbar, health, chat, tab list, scoreboard, titles, boss bar and F3
- [x] Title screen, server list, pause menu, statistics, achievements and
      persisted options with key rebinding
- [x] Audio: sound effects, music and volumes
- [x] Official asset setup with SHA-1 verification, resource packs with hot
      reloading, server resource packs and OptiFine-style pack features
- [x] Built-in mods (Right Shift in game) and client themes
- [x] A launcher with automatic updates

**Still missing**

- [ ] Client-side placement of plants, rails, buttons, levers, doors, beds,
      signs and redstone (they appear when the server answers)
- [ ] Picking an entity, and `Ctrl` + pick block, in creative mode
- [ ] Barrier block markers and boat splash particles
- [ ] Boss effects: darker sky and fog, boss and end-credits music
- [ ] Respiration and Aqua Affinity in the underwater fog
- [ ] Smooth Camera, Force Unicode Font, Spectator Outlines and Super Secret
      Settings
- [ ] The modding API (developed on a branch, not merged)
- [ ] Parity sign-off against vanilla (P13)

Singleplayer, Open to LAN and Realms are out of scope for now.

See the roadmap and [`docs/backlog.md`](docs/backlog.md) for the details.

## Workspace

| Crate | Responsibility |
| --- | --- |
| `umicraft-core` | Module registry, typed services, event bus, fixed-timestep scheduler, config |
| `umicraft-protocol` | Protocol 47 packets, framing, compression, encryption |
| `umicraft-net` | Tokio connection, login, ping, streaming play session |
| `umicraft-assets` | Official asset transport, verified cache, client jar and atlas |
| `umicraft-model` | 1.8 blockstates/models, parent chains, block registry, baked quads |
| `umicraft-world` | Block states, paletted chunk columns, world updates |
| `umicraft-game` | Game logic: movement, collision, items, inventory, combat, entities, particles |
| `umicraft-mesh` | Cube/model chunk mesher and texture-layer mapping |
| `umicraft-render` | wgpu renderer, camera, textures, HUD and UI draw-list pass |
| `umicraft-packext` | Resource-pack feature formats: custom sky, entity models, connected textures |
| `umicraft-ui` | Immediate-mode UI: layout, focus, widgets, font atlas, draw list |
| `umicraft-audio` | Sound index, decoding, attenuation, music and the audio thread |
| `umicraft-auth` | Launcher sessions, Microsoft and offline accounts, session join |
| `umicraft-builtin-mods` | Built-in mods: registry, settings and HUD placement |
| `umicraft-client` | Windowed play, headless session, screenshots and demos |
| `umicraft-launcher` | Installs, updates and starts the client |
| `umicraft-testkit` | Fake server, packet capture/replay, test utilities |

## Getting started

### With the launcher (players)

- Windows x86_64: download and run
  [umicraft-launcher-windows-x86_64-setup.exe](https://github.com/MATHIP6/umicraft/releases/download/launcher/umicraft-launcher-windows-x86_64-setup.exe).
  It installs for your user only, without administrator rights. The installer
  is not signed yet: Windows SmartScreen asks for a confirmation ("More info",
  then "Run anyway"). Without installing:
  [umicraft-launcher-windows-x86_64.zip](https://github.com/MATHIP6/umicraft/releases/download/launcher/umicraft-launcher-windows-x86_64.zip).
- Linux x86_64: download
  [umicraft-launcher-linux-x86_64.zip](https://github.com/MATHIP6/umicraft/releases/download/launcher/umicraft-launcher-linux-x86_64.zip),
  unzip it and run `./install.sh`. It installs the launcher for your user,
  without root, with an "Umicraft" entry in your applications menu; run it
  again to update, or `./install.sh --uninstall` to remove it. You can also
  skip the script and run `./umicraft-launcher` from the unzipped folder.
- Linux x86_64, Flatpak: download
  [umicraft-launcher-linux-x86_64.flatpak](https://github.com/MATHIP6/umicraft/releases/download/launcher/umicraft-launcher-linux-x86_64.flatpak)
  and run `flatpak install --user umicraft-launcher-linux-x86_64.flatpak`. It
  is not updated by `flatpak update`: install the new file to update.

The launcher installs Umicraft, keeps it up to date on the channel you choose
(stable, beta or nightly), downloads the official 1.8.8 assets from Mojang on
your machine the first time, and starts the game. See
[`docs/launcher.md`](docs/launcher.md).

### From source (developers)

#### Prerequisites

- A current stable Rust toolchain (edition 2021).
- A working wgpu backend: Vulkan on Linux, Metal on macOS, DX12 on Windows.
  A software Vulkan implementation (llvmpipe/Lavapipe) works for the offscreen
  screenshot path.
- An offline-mode 1.8.x server to connect to.

#### Download the official assets (first run)

Umicraft ships no Mojang asset. Before the first launch, download and verify
the official 1.8.8 client jar and assets once (SHA-1 checked, resumable):

```sh
cargo run --release -p umicraft-client -- --setup-assets
```

They are stored in the local Umicraft cache and reused on every later run. If
an official `.minecraft/versions/1.8.8` installation already exists, it is used
first and this step is not needed. Without assets the client falls back to
original procedural textures and font. No Mojang asset is stored in this
repository or in a release.

#### Run the graphical client

```sh
cargo run --release -p umicraft-client
cargo run --release -p umicraft-client -- 127.0.0.1 25565 --name Umicraft --view-distance 8
```

Without a host and port the window opens on the title screen, where
Multiplayer lists your saved servers. With a host and port it connects at
start. Always use `--release`: a debug build is several times slower.

**Controls**

| Input | Action |
| --- | --- |
| `W` `A` `S` `D` | Move |
| `Space` | Jump |
| `Shift` | Sneak |
| `Ctrl` | Sprint |
| Left click | Attack, or break a block |
| Right click | Use the item, or place a block |
| Middle click | Pick the targeted block |
| `1`–`9`, mouse wheel | Select the hotbar slot |
| `E` | Open the inventory |
| `Q` | Drop the held item |
| `T`, `/` | Open the chat, or start a command |
| `Tab` | Show the player list |
| `F2` | Take a screenshot |
| `F3` | Show the debug screen |
| `F5` | Change the perspective |
| `F11` | Toggle fullscreen |
| `C` | Zoom (Zoom mod) |
| Right `Shift` | Open the mods menu |
| `Esc` | Open the pause menu, or close the current screen |

Most of them can be changed in Options > Controls.

#### Other modes

```sh
# Render one offscreen frame to a PNG (no window needed)
cargo run --release -p umicraft-client -- 127.0.0.1 25565 --screenshot out.png

# Protocol-only client (no GPU)
cargo run -p umicraft-net --bin umicraft-headless -- 127.0.0.1 25565 --stay-secs 60
```

The `--ui-demo`, `--block-demo` and `--entity-demo` modes run server-less
acceptance scenes used during development.

## Development

Quality gates before any change:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

GPU smoke tests are opt-in because they need a working adapter:
`cargo test -p umicraft-client -- --ignored`.

## Contributing

Contributions are welcome: bug reports, feature ideas and pull requests. You can
also ask questions or talk about an idea on
[Discord](https://discord.gg/7EwBaNDag2).

### Finding something to work on

Look at the [open issues](https://github.com/MATHIP6/umicraft/issues): features
and fixes waiting for someone are written there, with their behaviour, design
notes and acceptance criteria. Comment on the issue you want to take, so two people
do not work on the same task, and ask there if anything is unclear.

### Clean-room rules

- **No Mojang assets** (textures, sounds, fonts, language files, models,
  logos) in the repository or in a pull request. The user downloads them.
- **No Mojang code** copied verbatim, and no decompiled sources or mappings
  committed.
- **No code or assets from other mods.** An existing mod may inspire a feature,
  but the implementation must be original and compatible with the project
  license.

### License of contributions

Unless you state otherwise, any contribution you submit for inclusion in
Umicraft is dual-licensed under MIT or Apache-2.0, as the rest of the project,
with no additional terms or conditions.

## Documentation

| Document | Contents |
| --- | --- |
| [`ROADMAP.md`](ROADMAP.md) | The path to parity with the vanilla client |
| [`UMICRAFT_SPEC.md`](UMICRAFT_SPEC.md) | Requirements and clean-room rules |
| [`docs/threading.md`](docs/threading.md) | Thread boundaries and queue sizes |
| [`docs/sources.md`](docs/sources.md) | Provenance for protocol and behavior facts |
| [`docs/perf-log.md`](docs/perf-log.md) | Benchmark baselines |
| [`docs/decisions/`](docs/decisions/) | Architecture decision records |
| [`docs/backlog.md`](docs/backlog.md) | Known gaps and follow-ups |

## License

Dual-licensed under MIT or Apache-2.0, at your option.
