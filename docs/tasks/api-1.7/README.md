# API 1.7 — entity looks

Status: **done** (2026-12-15). Design: ADR-0110. Base: API 1.6 (ADR-0109).

| # | Phase | Acceptance | State |
|---|---|---|---|
| 1.7.1 | ADR-0110 and this plan | ADR accepted | done |
| 1.7.2 | `umicraft-modapi-sys`: the look types and four host functions, `UMI_API_VERSION = 1.7`, header | layout tests; a 1.7 mod is refused by a 1.6 host | done |
| 1.7.3 | `umicraft-modhost`: the `appearance` permission, the per-mod look store, validation, the merged table | `DENIED` without the permission; limits; later mod wins; compat holds it off | done |
| 1.7.4 | Client: scale, opacity, model and items in the entity meshing; tag text, parameters, frame and extra lines; looks forgotten at session end | meshing and tag placement tests | done |
| 1.7.5 | `umicraft-modapi` (`InitCx::looks`, `Looks`), docs, template | fmt, clippy `-D warnings`, workspace tests | done |

## Frozen interface (spec §14 rule 11)

### Version

`UMI_API_VERSION = UmiVersion { major: 1, minor: 7 }`.

### Types (`look.rs`)

```rust
pub const UMI_LOOK_TARGET_ENTITY: u32 = 0; // `entity` is the server's entity id
pub const UMI_LOOK_TARGET_PLAYER: u32 = 1; // `uuid` is the player's UUID

#[repr(C)]
pub struct UmiLookTarget {
    pub kind: u32,       //  0
    pub entity: i32,     //  4
    pub uuid: [u8; 16],  //  8  big-endian, as on the wire
}                        // size 24 (align 4)

pub const UMI_LOOK_SCALE: u32 = 1;
pub const UMI_LOOK_OPACITY: u32 = 2;
pub const UMI_LOOK_MODEL: u32 = 4;
pub const UMI_LOOK_MODEL_PLAYER: i32 = -1;

#[repr(C)]
pub struct UmiBodyLook {
    pub size: u32,              //  0  size_of::<UmiBodyLook>()
    pub flags: u32,             //  4  UMI_LOOK_*
    pub scale: [f32; 3],        //  8  width, height, depth, 0.01..=16
    pub opacity: f32,           // 20  0..=1
    pub model: i32,             // 24  1.8 mob type id or UMI_LOOK_MODEL_PLAYER
    pub model_offset: [f32; 3], // 28  blocks, each within 16
}                               // size 40 (align 4)

pub const UMI_TAG_MAIN: u32 = 0;
pub const UMI_TAG_ABOVE: u32 = 1;
pub const UMI_TAG_BELOW: u32 = 2;
pub const UMI_TAG_TEAMS_ALWAYS: u32 = 0;
pub const UMI_TAG_TEAMS_NEVER: u32 = 1;            // hidden from players in a team
pub const UMI_TAG_TEAMS_HIDE_OTHER: u32 = 2;       // hidden from other teams
pub const UMI_TAG_TEAMS_HIDE_OWN: u32 = 3;         // hidden from the entity's team

#[repr(C)]
pub struct UmiTagState {
    pub distance: f32,     //  0  blocks, at most 256; negative = vanilla
    pub opacity: f32,      //  4  0..=1; negative = vanilla
    pub wall_opacity: f32, //  8  0..=1 behind blocks; negative = vanilla
    pub scale: f32,        // 12  at most 16; zero or negative = vanilla
    pub teams: u32,        // 16  UMI_TAG_TEAMS_*
}                          // size 20 (align 4)

#[repr(C)]
pub struct UmiTagLook {
    pub size: u32,             //  0  size_of::<UmiTagLook>()
    pub frame_color: u32,      //  4  0xAARRGGBB; alpha 0 = no frame
    pub text: UmiStr,          //  8  legacy `§` text, at most 256 UTF-16 units
    pub normal: UmiTagState,   // 24
    pub sneaking: UmiTagState, // 44
    pub pointed: UmiTagState,  // 64  while the local player points at the entity
}                              // size 88 (align 8)

pub const UMI_LOOK_SLOT_HELD: u32 = 0;
pub const UMI_LOOK_SLOT_FEET: u32 = 1;
pub const UMI_LOOK_SLOT_LEGS: u32 = 2;
pub const UMI_LOOK_SLOT_CHEST: u32 = 3;
pub const UMI_LOOK_SLOT_HEAD: u32 = 4;

#[repr(C)]
pub struct UmiItemLook {
    pub size: u32,     //  0  size_of::<UmiItemLook>()
    pub item: i16,     //  4  item id; -1 draws the slot empty
    pub damage: i16,   //  6
    pub nbt: UmiBytes, //  8  raw NBT compound as on the wire, at most 32 KiB; empty = none
}                      // size 24 (align 8)
```

An empty main tag text keeps the entity's name; an empty extra line is not drawn.

### Host functions (appended to `UmiHost`, any thread)

```rust
pub look_body: extern "C" fn(me: UmiModHandle, target: *const UmiLookTarget, look: *const UmiBodyLook) -> UmiStatus,
pub look_tag: extern "C" fn(me: UmiModHandle, target: *const UmiLookTarget, slot: u32, look: *const UmiTagLook) -> UmiStatus,
pub look_item: extern "C" fn(me: UmiModHandle, target: *const UmiLookTarget, slot: u32, look: *const UmiItemLook) -> UmiStatus,
pub look_clear: extern "C" fn(me: UmiModHandle) -> UmiStatus,
```

A null `look` removes the part. `DENIED` without `appearance` or while the mod is
not enabled; `INVALID_ARGUMENT` for a null target, an unknown kind or slot, a
`size` below the 1.7 one or a value out of range; `BUSY` past 4096 targets.

### Manifest

`[permissions] appearance = true`; server-compatible mode holds such a mod off.

### Rust API (`umicraft-modapi`)

`InitCx::looks() -> Looks` (`Copy`, `Send`, `Sync`): `body`, `tag`, `item` (each
taking a `Target` and an `Option` of the look) and `clear`; `Target::Entity(i32)`
and `Target::Player([u8; 16])`.
