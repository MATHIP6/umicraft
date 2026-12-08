# L1 — Launcher et canaux de mise à jour

> **Décision d'architecture :** [`docs/decisions/0099-launcher-update-channels.md`](../../decisions/0099-launcher-update-channels.md)
> **Branche :** `feat/launcher`
> **Statut :** plan validé (2026-11-28) ; phases 1 à 6 faites

## Objectif

Un launcher graphique minimal (`umicraft-launcher`, egui) qui installe le client
Umicraft, le met à jour automatiquement sur le canal choisi (stable, beta,
nightly), télécharge les assets Mojang au premier lancement avec le code
existant d'`umicraft-assets`, puis lance le client.

## Décisions du propriétaire

- Dépôt public : binaires sur GitHub Releases, manifestes sur GitHub Pages.
- Manifestes signés en ed25519.
- Plateformes : Linux x86_64 et Windows x86_64.
- GUI minimale en egui, crate séparée du stack de rendu.
- Mises à jour automatiques, sans confirmation (sauf retour en arrière en
  changeant de canal).
- Trois canaux : stable, beta, nightly (l'alpha est fusionnée dans la nightly).
- Nightly chaque nuit, seulement si `main` a bougé et que la CI est verte.

## Phases (un ou plusieurs commits chacune)

1. **[fait] Modèle de manifeste** (`manifest.rs`, `channel.rs`) : types serde,
   vérification de la signature, règles de version (plus récent, pas de retour en
   arrière dans un canal, canal attendu). Tests unitaires purs.
2. **[fait] Outil de release** (`src/bin/umicraft-release.rs`) : `keygen`, `manifest`
   (écrit le JSON depuis les archives), `sign`. Tests sur un aller-retour
   signer-vérifier.
3. **[fait] CI** : `release.yml` (tags `v*` vers stable ou beta selon le suffixe) et
   `nightly.yml` (cron, release `nightly` tournante), publication des manifestes
   sur `gh-pages`, garde-fou anti-assets Mojang sur les archives.
4. **[fait] Mise à jour** (`update.rs`, `install.rs`, `state.rs`) : téléchargement en
   `.part`, sha256, extraction, bascule atomique de `launcher.toml`, conservation
   de la version précédente, mode hors-ligne. Tests avec un serveur HTTP local :
   signature invalide, mauvais hash, coupure, déjà à jour, hors-ligne, rollback.
5. **[fait] Assets et lancement** (`assets.rs`, `launch.rs`) : `find_existing_jar` puis
   `run_setup` si besoin, puis lancement du client et fermeture du launcher.
6. **[fait] GUI** (`app.rs`, `view.rs`, `worker.rs`) : canal, versions, barre de progression, Jouer, notes de
   version, avertissement nightly. Worker tokio et `crossbeam-channel`.
   `default_fonts` d'epaint désactivé, police UI originale du projet.
6b. **[fait] Design** (`src/app/`) : la fenêtre au design de
   [`design-implementation.md`](design-implementation.md), avec le logo, les
   icônes SVG (`egui_extras`), Inter Regular, et des tests `egui_kittest`.
7. **Docs** : `docs/launcher.md`, `docs/sources.md`, spec §9 et §12.

## Étapes manuelles du propriétaire

- Générer la paire de clés avec `umicraft-release keygen` et stocker la clé
  privée dans le secret `UMICRAFT_RELEASE_SIGNING_KEY`.
- Activer GitHub Pages sur la branche `gh-pages`.

## Critères d'acceptation

- Sur une machine vierge (sans `.minecraft` ni cache), le launcher installe la
  dernière version du canal, télécharge les assets 1.8.8 et lance le client.
- Une nouvelle release sur le canal est installée au lancement suivant sans
  intervention.
- Un manifeste à la signature invalide, d'un autre canal ou plus ancien est
  refusé ; une archive au mauvais hash n'est jamais installée.
- Hors-ligne, la version installée se lance.
- Passer de nightly à stable propose un retour en arrière confirmé.

## Hors périmètre v1

Mise à jour du launcher par lui-même, macOS, comptes dans le launcher, mises à
jour différentielles.
