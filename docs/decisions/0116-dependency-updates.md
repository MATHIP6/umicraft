# 0116. Dependency updates and security advisories

Status: accepted (owner request, 2026-12-27).

## Context

Dependabot opened one pull request per crate every week, mostly for patch
releases. Meanwhile CI ran `cargo deny check licenses bans` only, so known
vulnerabilities in `Cargo.lock` (`serde_json`, `url`, `ctutils`,
`curve25519-dalek`) went unnoticed.

## Decision

- **Monthly version updates.** Patch releases share one pull request. `eframe`
  and the `egui*` crates share another, because they only build at the same
  version. Other updates keep their own pull request.
- **CI checks the advisories** of the workspace lockfile (`cargo deny check
  advisories`).
- **Unmaintained crates** fail the check only as direct dependencies.
- **Two advisories are ignored** in `deny.toml`:
  - `RUSTSEC-2023-0071` (`rsa` 0.9): a timing attack that recovers a private key.
    The client only encrypts with the server's public key; private keys exist
    only in tests and in `umicraft-testkit`. The fix needs `rsa` 0.10.
  - `RUSTSEC-2026-0724` (`zbus` 5, through `keyring`): a crafted D-Bus message can
    cut the connection. The client is not a D-Bus service, so the effect is limited
    to failed keyring calls. The fix needs `zbus` 6.

## Consequences

- A new advisory can turn CI red without any change here. This also holds back
  releases and nightlies, which require a green CI run (ADR-0099).
- An ignored advisory must be reviewed again when `rsa` or `keyring` is updated.
