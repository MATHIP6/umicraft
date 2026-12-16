# API 1.8: screen buttons and the world environment

Status: **done** (2026-12-15). Design: ADR-0111.

| Phase | What | Status |
|---|---|---|
| 1.8.1 | ADR, plan, ABI (`screen_button`, `world_env`), header, layout tests | done |
| 1.8.2 | Host: per-mod screen state, merged table, `@screen` clicks | done |
| 1.8.3 | Client: game menu and inventory buttons, environment override | done |
| 1.8.4 | `umicraft-modapi` `Screen` handle, docs, template | done |

## Frozen interface

Appended to `UmiHost` after `look_clear`:

```c
UmiStatus (*screen_button)(UmiModHandle me, uint32_t slot, UmiStr key, UmiStr label);
UmiStatus (*world_env)(UmiModHandle me, int32_t dimension);
```

Constants: `UMI_SCREEN_MENU_ACHIEVEMENTS` 0, `UMI_SCREEN_MENU_STATS` 1,
`UMI_SCREEN_INVENTORY_COSMETICS` 2, `UMI_SCREEN_INVENTORY_BUTTON` 3 (the first of
seven, 3 to 9), `UMI_SCREEN_SLOTS` 10, `UMI_SCREEN_BUTTON_MODULE` `"@screen"`,
`UMI_WORLD_ENV_NONE` `INT32_MIN`. Limits: key 1 to 64 bytes, label at most 64
UTF-16 units.
