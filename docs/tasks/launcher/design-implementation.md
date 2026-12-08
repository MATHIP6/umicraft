# Implémenter le design du launcher Umicraft (egui)

> Destinataire : l'agent de code chargé de remplacer l'interface provisoire
> d'`umicraft-launcher` par le nouveau design.
> Références : le brief de design (`design-brief.md`), [`docs/launcher.md`](../../launcher.md),
> [`ADR-0099`](../../decisions/0099-launcher-update-channels.md).
> Maquettes : canvas « Umicraft launcher », <https://claude.ai/artifact/Wkv27zytXCQJctwZ2asRXP>
> (une maquette par état, plus une planche « Jetons de design »).
> Ce fichier fait foi pour les valeurs. En cas d'écart avec les maquettes, suis ce fichier
> et signale l'écart.

## 0. Périmètre et règles

- Tu changes **uniquement l'affichage**. La logique (vérification, téléchargements,
  canaux, retour en arrière, lancement) existe déjà. Ne la modifie pas, sauf pour
  exposer à l'interface une donnée qui lui manque. Dans ce cas, dis-le dans ta PR.
- N'ajoute **aucune** fonction : pas de menu, de réglage, de connexion ni d'actualités.
- Les textes de l'interface restent **en anglais**, mot pour mot comme au §6.
- Rien de Minecraft ni de Mojang : pas de texture, de police, de vert « herbe » ni de
  capture d'écran. Le texte peut nommer « Minecraft 1.8.8 » de façon factuelle.
- Pas d'emoji ni de caractère hors Latin de base dans le texte, à l'exception de `…`
  (U+2026), présent dans Inter. Les icônes sont des SVG (§5).
- Les API egui citées ici datent des versions 0.29 à 0.31. Adapte-les à la version
  indiquée dans `Cargo.toml` : par exemple, `Rounding` devient `CornerRadius` en 0.31.
  Ne change pas de version d'egui sans raison.

## 1. Fenêtre

| Propriété | Valeur |
|---|---|
| Taille intérieure | **600 × 380** points logiques |
| Redimensionnable | non (`with_resizable(false)`, taille min = max = 600 × 380) |
| Bordure | barre de titre **système** (pas de fenêtre sans bordure) |
| Titre | `Umicraft launcher` (la version du launcher s'affiche maintenant dans la fenêtre) |
| Fond | `#0E0E11` sur toute la fenêtre |

```rust
let viewport = egui::ViewportBuilder::default()
    .with_title("Umicraft launcher")
    .with_inner_size([600.0, 380.0])
    .with_min_inner_size([600.0, 380.0])
    .with_max_inner_size([600.0, 380.0])
    .with_resizable(false);
```

**Échelle 200 %** : n'impose pas `pixels_per_point`. Laisse egui suivre l'échelle du
système. Toutes les valeurs de ce document sont en points logiques. Les images sont
en SVG, donc nettes à toutes les échelles.

## 2. Ressources à ajouter

```
assets/
  umicraft-mark.svg        # logo fourni par le propriétaire (silhouette blanche, fond transparent)
  icons/
    chevron-down.svg  chevron-up.svg  check.svg  warning.svg  error.svg
    info.svg  external.svg  play.svg  retry.svg
  fonts/
    Inter-SemiBold.ttf     # déjà présente
    Inter-Regular.ttf      # À AJOUTER (même famille, SIL OFL 1.1)
    OFL.txt                # licence d'Inter, si elle n'est pas déjà dans le dépôt
```

- **Logo** : le propriétaire a fait une version SVG. Récupère-la auprès de lui si elle
  n'est pas encore dans le dépôt. Ne la redessine pas. Elle doit être **blanche** (`#FFFFFF`)
  sur fond transparent, parce que les teintes sont appliquées par le code (§4.8).
  Proportions d'origine : environ 992 × 891.
- **Inter Regular** : prends `Inter-Regular.ttf` dans la release officielle
  (<https://github.com/rsms/inter/releases>), et non sur Google Fonts. Si tu n'as
  pas accès au réseau, arrête-toi et demande le fichier.
- **Icônes** : sources au §5. Ce sont des créations originales pour le projet,
  sous la licence du dépôt.
- Ajoute dans le fichier des licences du dépôt (ou dans `assets/README.md`) une ligne par
  ressource : nom, source, licence.

Chargement des SVG : active la fonction `svg` d'`egui_extras` et appelle
`egui_extras::install_image_loaders(&cc.egui_ctx)` au démarrage. Charge ensuite chaque
image avec `egui::include_image!("../assets/…")`.

## 3. Jetons de design

Crée un module `theme.rs` (ou équivalent) qui ne contient que ces constantes.
N'écris aucune couleur en dur ailleurs.

### 3.1 Couleurs

```rust
use egui::Color32;
const fn rgb(r: u8, g: u8, b: u8) -> Color32 { Color32::from_rgb(r, g, b) }
// Les valeurs avec alpha utilisent Color32::from_rgba_unmultiplied à l'exécution (pas const).

// Fonds et texte
pub const BG_WINDOW: Color32      = rgb(0x0E, 0x0E, 0x11);
pub const CONTROL_BG: Color32     = rgb(0x16, 0x15, 0x18);
pub const CONTROL_HOVER: Color32  = rgb(0x24, 0x23, 0x27); // aussi : élément choisi du menu, sélecteur ouvert
pub const CONTROL_PRESSED: Color32= rgb(0x1C, 0x1B, 0x1F);
pub const MENU_BG: Color32        = rgb(0x18, 0x17, 0x1B);
pub const BORDER: Color32         = rgb(0x2E, 0x2D, 0x33);
pub const BORDER_HOVER: Color32   = rgb(0x3A, 0x39, 0x40);
pub const TEXT: Color32           = rgb(0xF5, 0xF7, 0xFA); // principal, versions
pub const TEXT_CONTROL: Color32   = rgb(0xE5, 0xE5, 0xE8); // boutons secondaires, ligne d'état
pub const TEXT_SECONDARY: Color32 = rgb(0xB3, 0xBA, 0xCC);
pub const TEXT_MUTED: Color32     = rgb(0x8A, 0x8A, 0x93); // libellés, "none", "checking…", compteur

// Accent
pub const ACCENT: Color32         = rgb(0x7C, 0x3A, 0xED); // Play repos
pub const ACCENT_HOVER: Color32   = rgb(0x8B, 0x4D, 0xF5);
pub const ACCENT_PRESSED: Color32 = rgb(0x6D, 0x28, 0xD9); // aussi : Play pendant le lancement
pub const PROGRESS_FILL: Color32  = rgb(0x8B, 0x5C, 0xF6);
pub const PROGRESS_TRACK: Color32 = rgb(0x1F, 0x1E, 0x23);
pub const LINK: Color32           = rgb(0xB7, 0x8B, 0xFF); // liens, icône info
pub const LINK_HOVER: Color32     = rgb(0xD2, 0xB6, 0xFF);
pub const SPINNER: Color32        = rgb(0xA6, 0x6C, 0xFF); // spinner et coche "Ready"
pub const FOCUS_RING: Color32     = rgb(0xA6, 0x6C, 0xFF);

// Avertissements (orange)
pub const WARN_TEXT: Color32 = rgb(0xFC, 0xC2, 0x7A);
pub const WARN_ICON: Color32 = rgb(0xF5, 0x9E, 0x0B);
// WARN_BG     = rgba(245,158, 11, 18)   (#F59E0B12)
// WARN_BORDER = rgba(245,158, 11, 66)   (#F59E0B42)

// Erreurs (rouge)
pub const ERR_TEXT: Color32 = rgb(0xFC, 0xA5, 0xA5);
pub const ERR_ICON: Color32 = rgb(0xF8, 0x71, 0x71);
// ERR_BG      = rgba(239, 68, 68, 20)   (#EF444414)
// ERR_BORDER  = rgba(239, 68, 68, 77)   (#EF44444D)

// Encadré du retour en arrière (violet)
// CHOICE_BG     = rgba(124, 58,237, 26) (#7C3AED1A)
// CHOICE_BORDER = rgba(166,108,255, 82) (#A66CFF52)

// Canaux : pastille / texte de l'avertissement
pub const STABLE_DOT: Color32  = rgb(0xA6, 0x6C, 0xFF);
pub const BETA_DOT: Color32    = rgb(0xF5, 0xB8, 0x4B);
pub const BETA_NOTE: Color32   = rgb(0xF2, 0xC4, 0x6D);
pub const NIGHTLY_DOT: Color32 = rgb(0xFB, 0x71, 0x85);
pub const NIGHTLY_NOTE: Color32= rgb(0xF5, 0x9A, 0xA6);

pub const DISABLED_OPACITY: f32 = 0.40;
pub const WATERMARK_OPACITY: f32 = 0.045;
```

### 3.2 Typographie

egui ne gère pas les graisses dans une même famille. Déclare donc **deux familles
nommées** : `FontFamily::Proportional` = Inter Regular, et
`FontFamily::Name("semibold".into())` = Inter SemiBold.

| Rôle | Taille | Famille | Hauteur de ligne |
|---|---|---|---|
| Mot « Umicraft » (tête) | 20 | semibold | — |
| Mot « Umicraft » (état 9) | 24 | semibold | — |
| Libellé de Play | 17 | semibold | — |
| Libellé de Retry | 15 | semibold | — |
| Versions (valeurs) | 14 | regular | 22 |
| Nom de canal (menu) | 14 | semibold | — |
| Ligne d'état | 13 | regular | 18 |
| Boutons secondaires, sélecteur de canal | 13 | semibold | — |
| Texte de l'encadré du retour en arrière | 13 (versions en semibold) | regular | 19 |
| Message d'erreur (état 9) | 13 | regular | 19 |
| Avertissements et erreurs | 12.5 | regular | 17 |
| Libellés `Installed`, `Available`, `Channel` | 12 | regular | — |
| Lien `Release notes` | 12 | semibold | — |
| Compteur de progression | 12 | regular | — |
| Avertissement de canal, descriptions du menu | 12 | regular | 16 et 17 |
| `launcher 0.1.0` | 11 | regular | — |

Note : la maquette demande des chiffres tabulaires, mais egui ne gère pas les
fonctionnalités OpenType. Compense en **alignant à droite** le compteur de progression,
pour que ses chiffres ne fassent pas bouger le reste de la ligne.

### 3.3 Rayons, bordures, ombres

| Élément | Rayon | Bordure |
|---|---|---|
| Play, Retry, boutons secondaires, sélecteur de canal, encadrés de message | 8 | 1 pt (Play n'a pas de bordure) |
| Menu des canaux | 10 | 1 pt `BORDER` |
| Élément du menu | 7 | aucune |
| Barre de progression (piste et remplissage) | 3 | aucune |
| Pastille de canal | cercle de 7 × 7 | aucune |

Ombre du menu : `egui::epaint::Shadow { offset: [0, 16], blur: 40, spread: 0, color: rgba(0,0,0,140) }`.
Les champs ont changé selon les versions : adapte-les. Si l'ombre floue coûte trop,
garde seulement la bordure.

## 4. Mise en page

La fenêtre a une taille fixe : **place les éléments en coordonnées absolues** dans le
rectangle 600 × 380 (`ui.put(rect, …)`, ou un `Painter` et `ui.interact`). Ne dépends
pas des espacements par défaut d'egui. L'origine est le coin haut gauche de la zone
cliente.

```
x: 24 ................................................ 576
y 22  ┌ [logo 28] 10 Umicraft 10 launcher 0.1.0     Channel 10 [● Stable  v] ┐  h 36
y 58  └──────────────────────────────────────────────────────────────────────┘
      22
y 80  Installed (x24, w84) 12  0.3.0 (x120)                                      h 22
      6
y108  Available               0.3.0                          Release notes ↗    h 22
      10
y140  (Beta/Nightly) [!] Beta builds preview…  (x120)                            h 16
      14
      ┌ zone des messages, alignés EN BAS, écart 8 ─────────────────────────────┐
      └─────────────────────────────────────────────────────────── y 294 ───────┘
      14
y308  [icône] Ligne d'état ..............  4.2 / 16.3 MB   20 [Retry] 10 [ Play ]  h 48
      ▬▬▬▬▬▬ barre ▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬
y356
```

### 4.1 Tête (y 22 → 58, centrée verticalement sur 40)

- Logo : largeur 28 (hauteur ≈ 25 selon les proportions), x = 24.
- `Umicraft` : 20 semibold, `TEXT`, à x = 62.
- `launcher 0.1.0` : 11 regular, `TEXT_MUTED`, 10 pt après le mot, sa ligne de base
  5 pt plus bas que le centre (il s'aligne visuellement sur le bas du mot).
- Sélecteur de canal, bord droit à x = 576 : hauteur 34, largeur min. 128, marge
  interne 12 à gauche et 10 à droite. Il contient, dans l'ordre, la pastille du canal
  (7 × 7), un écart de 8, le nom du canal (13 semibold, `TEXT_CONTROL`), puis un
  chevron de 14 en `TEXT_SECONDARY` contre le bord droit.
- `Channel` : 12 regular, `TEXT_MUTED`, 10 pt à gauche du sélecteur.
- Si le sélecteur est désactivé, le libellé **et** le bouton passent à 40 % d'opacité.

### 4.2 Versions

- Colonne des libellés : x = 24, largeur 84. Les valeurs commencent à x = 120.
- Ligne 1 (y 80) : `Installed` puis la version. S'il n'y en a pas : `none` en `TEXT_MUTED`.
- Ligne 2 (y 108) : `Available` puis la version, ou `checking…` en `TEXT_MUTED`
  pendant la vérification, ou `unknown (offline)` en `TEXT_MUTED` si la vérification
  a échoué.
- `Release notes` suivi de l'icône externe (11 pt, écart 5) : aligné à droite sur
  x = 576, sur la ligne 2. Il n'apparaît **que** si une version disponible est connue.
  Couleur `LINK`, et `LINK_HOVER` avec le curseur main au survol. Il ouvre l'URL des
  notes de version dans le navigateur (garde la logique actuelle).
- Valeurs sur **une ligne**, jamais de retour à la ligne. Si une valeur déborde de
  sa place (de x = 120 jusqu'au lien moins 12), coupe-la avec `…` et affiche la valeur
  complète au survol : `egui::Label::new(text).truncate()` puis `.on_hover_text(full)`.
  À cette largeur, une version nightly de 32 caractères tient en entier.

### 4.3 Avertissement de canal (Beta et Nightly seulement)

Une ligne à y = 140, alignée sur la colonne des valeurs (x = 120) : icône
`warning` de 13 pt, écart 7, puis le texte en 12 regular. Couleur du texte et de
l'icône : `BETA_NOTE` ou `NIGHTLY_NOTE`.

- Beta : `Beta builds preview the next release and may have bugs.`
- Nightly (version courte, pour tenir sur une ligne) : `Nightly builds are untested and may not work.`

Le texte complet de Nightly apparaît dans le menu (§4.7).

### 4.4 Zone des messages

- Elle occupe l'espace entre le bloc du dessus (bas de la ligne 2, ou de
  l'avertissement de canal s'il est affiché, plus 14) et y = 294.
- Les messages sont **empilés à partir du bas**, avec un écart de 8 entre eux. Ainsi,
  un seul message reste près du pied de fenêtre.
- Chaque message est un encadré : largeur 552 (x 24 → 576), marge interne 8 en
  vertical et 12 en horizontal, rayon 8, bordure 1. Il contient une icône de 14 pt
  alignée sur la première ligne (décalée de 1,5 pt vers le bas), un écart de 9, puis
  le texte en 12.5 sur des lignes de 17.
- Texte : retour à la ligne libre, **2 lignes au plus**. Au-delà, coupe avec `…`
  (`LayoutJob` avec `wrap.max_rows = 2` et `overflow_character = Some('…')`), et
  affiche le texte complet au survol de l'encadré. Écris aussi le texte complet dans
  le journal.
- Avertissement : fond `WARN_BG`, bordure `WARN_BORDER`, texte `WARN_TEXT`, icône
  `warning` en `WARN_ICON`.
- Erreur : fond `ERR_BG`, bordure `ERR_BORDER`, texte `ERR_TEXT`, icône `error` en
  `ERR_ICON`.
- Un message qui contient une URL (le message « launcher trop ancien ») affiche
  l'URL sans `https://`, comme un lien cliquable en `LINK`, en 12.5 semibold.
  Le clic ouvre l'URL complète dans le navigateur.
- Pire cas à vérifier : Nightly, avertissement de canal et 3 messages de 2 lignes.
  Tout doit tenir sans chevauchement (voir la maquette 8).

### 4.5 Encadré du retour en arrière (état 6)

Il se place dans la zone des messages, comme un message, mais avec un style à lui :

- Fond `CHOICE_BG`, bordure `CHOICE_BORDER`, rayon 8, marge interne 12 en vertical
  et 14 en horizontal.
- Le texte, en 13 regular sur des lignes de 19 et en `TEXT_CONTROL`, avec les deux
  versions en semibold et en `TEXT` :
  `The stable channel offers 0.3.0, older than the installed 0.4.0-nightly.20261128+g7a103a0.`
  Le nom du canal et les versions sont des variables.
- 12 pt plus bas, deux boutons secondaires (§4.9), avec un écart de 8 entre eux :
  `Install <version du canal>` et `Keep <version installée>`.
  - Si la version installée dépasse 12 caractères, le libellé n'en garde que les 12
    premiers, suivis de `…`. Exemple : `Keep 0.4.0-nightly…`.
  - Les deux boutons ont le même poids. N'en mets aucun en avant.

### 4.6 Pied de fenêtre (y 308 → 356)

- **Play** : 156 × 48, bord droit à x = 576. Il contient l'icône `play` (14 pt), un
  écart de 10, puis `Play` en 17 semibold blanc, centrés ensemble.
  - Repos : `ACCENT`. Survol : `ACCENT_HOVER`. Appuyé : `ACCENT_PRESSED`.
  - Un liseré clair de 1 pt en haut, à l'intérieur (`rgba(255,255,255,31)`), est
    facultatif.
  - Désactivé : 40 % d'opacité. Il n'a ni survol, ni curseur main.
  - Lancement (état 5) : fond `ACCENT_PRESSED`, et un spinner blanc de 16 pt à la
    place de l'icône `play`. Le bouton ne réagit plus.
- **Retry** (état 7 seulement) : 10 pt à gauche de Play. Hauteur 48, marge interne
  de 22 de chaque côté. Il contient l'icône `retry` (15 pt), un écart de 8, puis
  `Retry` en 15 semibold, en style secondaire (§4.9).
- **Ligne d'état et progression** : de x = 24 jusqu'au bouton le plus à gauche moins 20.
  - Ligne d'état : icône de 14 pt, écart 8, texte en 13 regular, `TEXT_CONTROL`
    (`ERR_TEXT` en cas d'erreur). Une seule ligne, coupée avec `…` si elle déborde.
  - Compteur (`4.2 / 16.3 MB`, `1234 / 3170 files`) : sur la même ligne, aligné à
    droite, en 12 regular, `TEXT_MUTED`.
  - Barre (seulement si un total est connu) : 9 pt sous la ligne d'état, hauteur 6,
    piste `PROGRESS_TRACK`, remplissage `PROGRESS_FILL`, rayons 3. Dessine-la toi-même
    avec le painter plutôt qu'avec `egui::ProgressBar`, pour respecter les valeurs
    exactes. Le remplissage avance sans animation : il suit la valeur à chaque image.
  - Avec la barre, l'ensemble (18 + 9 + 6 = 33 pt) est centré verticalement dans les
    48 pt du pied. Sans la barre, la ligne d'état seule est centrée.
- Icône de la ligne d'état :

| Type | Icône | Couleur |
|---|---|---|
| attente | spinner de 14 pt, trait de 2, 0,9 s par tour (`egui::Spinner::new().size(14.0).color(SPINNER)` convient) | `SPINNER` |
| prêt | `check` | `SPINNER` |
| erreur | `error` | `ERR_ICON` |
| choix à faire | `info` | `LINK` |
| téléchargement avec barre | aucune | — |

### 4.7 Menu des canaux

- Il s'ouvre au clic sur le sélecteur, s'il est actif. Utilise un `egui::Area` en
  `Order::Foreground` à la position fixe (246, 64) : largeur 330, bord droit à
  x = 576. Le menu tient dans la fenêtre. Il n'ouvre **pas** de fenêtre secondaire.
- Pendant que le menu est ouvert, le sélecteur prend le fond `CONTROL_HOVER`, une
  bordure `ACCENT` et le chevron vers le haut.
- Menu : fond `MENU_BG`, bordure 1 pt `BORDER`, rayon 10, marge interne 6, ombre
  (§3.3). Il contient 3 éléments empilés, avec un écart de 2.
- Élément : marge interne de 9 en haut, 10 en bas, 10 sur les côtés, rayon 7. Fond
  `CONTROL_HOVER` s'il est choisi, au survol ou au focus, transparent sinon.
  - Ligne 1 : la pastille, un écart de 8, le nom en 14 semibold `TEXT`, puis une
    `check` de 15 pt en `LINK` contre le bord droit si l'élément est choisi.
  - Ligne 2, 4 pt plus bas : retrait de 15. Pour Beta et Nightly, une icône `warning`
    de 12 pt et un écart de 6. Puis la description en 12 regular sur des lignes de 17,
    avec retour à la ligne.

| Canal | Description | Couleur |
|---|---|---|
| Stable | `Released, tested versions. Recommended for everyone.` | `TEXT_SECONDARY`, pas d'icône |
| Beta | `Beta builds preview the next release and may have bugs.` | `BETA_NOTE` |
| Nightly | `Nightly builds are made from the latest code every night. They are untested and may not work.` | `NIGHTLY_NOTE` |

- Choisir un canal ferme le menu, enregistre le choix et relance tout de suite la
  vérification. Il n'y a ni bouton « appliquer » ni confirmation. Branche ce
  comportement sur la logique existante.
- `Échap` ou un clic hors du menu le ferme sans rien changer.
- Clavier : les flèches haut et bas déplacent le focus, `Entrée` choisit.

### 4.8 Logo et filigrane

- Tête : `umicraft-mark.svg`, largeur 28, teinte `TEXT`.
- Filigrane : le même SVG, de largeur 300, placé de sorte que son coin bas droit soit
  à (600 + 56, 380 + 64). Il dépasse donc de la fenêtre et se trouve coupé. Teinte
  blanche à 4,5 % d'alpha : `Image::tint(Color32::from_rgba_unmultiplied(255, 255, 255, 11))`.
  Dessine-le **en premier**, sous tout le reste. Il ne réagit à rien.
- État 9 : logo de largeur 56, centré (§4.10).

### 4.9 Contrôles secondaires (Retry, boutons du retour en arrière, sélecteur de canal)

| État | Fond | Bordure | Texte |
|---|---|---|---|
| repos | `CONTROL_BG` | `BORDER` | `TEXT_CONTROL` |
| survol | `CONTROL_HOVER` | `BORDER_HOVER` | `TEXT` |
| appuyé | `CONTROL_PRESSED` | `BORDER_HOVER` | `TEXT_CONTROL` |
| désactivé | comme au repos, à 40 % d'opacité | | |

Boutons du retour en arrière : hauteur 34, marge interne de 14 de chaque côté,
13 semibold.

**Pour tous les contrôles** :
- Focus clavier : un anneau de 2 pt en `FOCUS_RING`, décalé de 2 pt vers l'extérieur
  et suivant le même rayon. Il n'apparaît qu'à la navigation au clavier.
- Les couleurs changent en fondu de 120 ms (`ctx.animate_bool_with_time`). C'est la
  seule animation, avec le spinner.
- Désactivé : utilise `ui.add_enabled_ui(false, …)` pour bloquer l'interaction, et
  `ui.multiply_opacity(0.4)` (ou `set_opacity`) pour l'apparence. N'utilise pas le
  grisé par défaut d'egui, qui ne donne pas le même rendu.

Je recommande d'écrire **un petit widget maison par type de bouton**
(`ui.allocate_exact_size`, puis `painter.rect`, puis le texte et l'icône), plutôt que
de régler `egui::Visuals`. Les valeurs exactes sont plus faciles à tenir ainsi.

### 4.10 État 9 : le launcher ne peut pas démarrer

Pas de tête, pas de versions, pas de pied. Au centre de la fenêtre, une colonne avec
un écart de 14 entre les éléments :

1. le logo, de largeur 56 ;
2. `Umicraft` en 24 semibold ;
3. 6 pt de plus, puis une ligne avec l'icône `error` (16 pt, `ERR_ICON`), un écart de
   8 et le message en 13 regular sur des lignes de 19, en `ERR_TEXT`. Largeur max. 420,
   texte aligné à gauche.

Le filigrane reste affiché. Il n'y a **aucune action**.

## 5. Icônes (SVG à créer dans `assets/icons/`)

Grille de 16, `stroke-linecap` et `stroke-linejoin` à `round`. Toutes sont
**blanches** : la couleur vient de la teinte appliquée par le code
(`egui::Image::tint`).

```svg
<!-- chevron-down.svg -->
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#fff" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M4 6l4 4 4-4"/></svg>
<!-- chevron-up.svg -->
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#fff" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M4 10l4-4 4 4"/></svg>
<!-- check.svg -->
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3.2 8.6l3 3 6.6-7.2"/></svg>
<!-- warning.svg -->
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#fff" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M8 2.2l6.3 11.3H1.7z"/><path d="M8 6.6v3.2"/><path d="M8 11.8h.01"/></svg>
<!-- error.svg -->
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#fff" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="6.2"/><path d="M8 4.8v3.8"/><path d="M8 11.2h.01"/></svg>
<!-- info.svg -->
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#fff" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="6.2"/><path d="M8 7.4v3.8"/><path d="M8 4.8h.01"/></svg>
<!-- external.svg -->
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3h7v7"/><path d="M13 3L4 12"/></svg>
<!-- play.svg (plein) -->
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M4.5 2.6v10.8L13.2 8z" fill="#fff"/></svg>
<!-- retry.svg -->
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M13.2 8A5.2 5.2 0 1 1 11.6 4.3"/><path d="M13.4 2.4v3.4H10"/></svg>
```

Les points (`h.01`) se voient grâce au bout arrondi. Si le rendu SVG d'egui les fait
disparaître, remplace-les par un petit cercle plein de rayon 0,9.

## 6. Correspondance entre états et affichage

« Canal actif » veut dire que le sélecteur réagit. « Play » indique si le bouton est
actif.

| # | État (§3 du brief) | Ligne d'état et icône | Barre et compteur | Messages | Canal actif | Play | Retry |
|---|---|---|---|---|---|---|---|
| 1 | Vérification | `Checking the <canal> channel…` + spinner | non | — | non | non | non |
| 2 | Téléchargement du client | `Downloading Umicraft`, sans icône | oui, `4.2 / 16.3 MB` | — | non | non | non |
| 3 | Assets, sous-étapes sans total | `Checking the Minecraft 1.8.8 assets…`, `Finding the Minecraft 1.8.8 files…`, `Downloading the asset index…` + spinner | non | — | non | non | non |
| 3 | Assets, sous-étapes avec total | `Downloading the Minecraft 1.8.8 client` (octets), `Downloading the Minecraft assets` (fichiers), sans icône | oui, `X / Y MB` ou `1234 / 3170 files` | — | non | non | non |
| 4 | Prêt | `Ready to play.` + coche | non | — | oui | **oui** | non |
| 5 | Lancement | `Starting Umicraft…` + spinner | non | — | non | spinner, inactif | non |
| 6 | Retour en arrière | `Choose a version to continue.` + info | non | encadré du §4.5 | **oui** | non | non |
| 7 | Échec, rien à lancer | `Nothing to launch.` + erreur (texte rouge) | non | 1 erreur (rouge) | oui | non | **oui** |
| 8 | Prêt avec avertissements | comme l'état 4 | non | 1 à 3 avertissements (orange) | oui | **oui** | non |
| 9 | Ne peut pas démarrer | voir §4.10 | — | — | — | — | — |

Pour la sous-étape `Downloading the Minecraft assets`, le brief met le compteur entre
parenthèses dans la phrase. Ici, il va **à droite**, en `1234 / 3170 files`, pour ne
pas faire bouger la phrase.

Pendant tous les états, la tête et le bloc des versions restent affichés. Les
transitions entre états sont instantanées. Seules les couleurs changent en fondu
(§4.9).

Textes des messages, à garder tels quels, avec la raison technique insérée :

- `Cannot install Umicraft: <raison>` (erreur)
- `This release needs launcher <version> or newer: download it from <url>`
  (erreur dans l'état 7, avertissement dans l'état 8)
- `Update check failed: <raison>` (avertissement)
- `Mojang assets incomplete (<raison>); the game starts without them` (avertissement)
- `Installing <version> failed: <raison>` (avertissement)

## 7. Interactions (rappel du brief)

- Changer de canal relance aussitôt la vérification et la mise à jour.
- Pendant une vérification, un téléchargement ou un lancement, le sélecteur de canal
  est désactivé.
- Une mise à jour normale ne demande aucune confirmation. Seul l'état 6 demande un
  choix.
- Play lance le jeu, puis ferme le launcher.
- Fermer la fenêtre pendant un téléchargement l'interrompt sans dommage. Le
  comportement ne change pas.
- `Entrée` déclenche Play quand Play a le focus. Un raccourci global est une piste
  future : ne l'ajoute pas.

## 8. Vérifications avant la PR

1. Fais une capture de chaque état du §6 et du menu ouvert, à 100 % et à 200 %.
   Compare-les aux maquettes du canvas. Tolérance : ±2 pt sur les positions, couleurs
   exactes.
2. Le pire cas de l'état 8 tient sans chevauchement : Nightly, version de 32
   caractères, avertissement de canal et 3 messages de 2 lignes.
3. Un message de 3 lignes est coupé à 2 lignes avec `…`, et le texte complet
   s'affiche au survol.
4. Une version plus longue que sa place est coupée avec `…`, et la valeur complète
   s'affiche au survol.
5. Le menu des canaux tient dans la fenêtre, se ferme avec `Échap` et au clic à
   l'extérieur, et le changement de canal relance la vérification.
6. On peut parcourir tous les contrôles au clavier, et l'anneau de focus est visible.
7. Le filigrane ne gêne aucun clic.
8. Aucune couleur n'est écrite en dur hors de `theme.rs`.
9. Les licences d'Inter, du logo et des icônes sont indiquées dans le dépôt.
10. `cargo clippy` et les tests existants passent, et la logique du launcher n'a pas
    changé. Vérifie-le dans le diff.

Dans la PR, joins les captures et liste les écarts avec la maquette, avec leur raison.
Par exemple : l'ombre du menu simplifiée, ou les chiffres qui ne sont pas tabulaires.
