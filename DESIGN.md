# DESIGN.md — ScreenApp

## 1. Identité

- **Type d'interface** : Operate (petit utilitaire de réglages, ouvert quelques secondes).
- **Vibe** : chambre noire, instrument, discret.
- **Idée directrice** : un appareil photo, pas un site web. Graphite chaud comme un boîtier, une seule lumière ambre comme la lampe inactinique d'une chambre noire. L'ambre signale ce qui est actif ou cliquable en priorité, rien d'autre.
- **Interdits** : dégradés, emoji, pastilles d'icônes colorées, violet/cyan, grosses ombres, coins très arrondis.

## 2. Typographie

- Texte : Segoe UI Variable Text (Windows 11), sinon Segoe UI.
- Titres et nom de l'app : Segoe UI Variable Display, sinon Segoe UI.
- Icônes : Segoe Fluent Icons, sinon Segoe MDL2 Assets, toujours monochromes (MUTED, ACCENT si actif ou survolé).
- Échelle (DIP) : titre 24 semi-gras, h2 14.5, corps 13.5, petit 12, libellé de section 11 semi-gras en capitales, touches 12 semi-gras.
- Une ligne par défaut, jamais de débordement : retour à la ligne interdit, « … » si le texte ne tient pas. Les paragraphes utilisent les formats `*_wrap` explicitement.

## 3. Couleurs (sombre par défaut, clair disponible)

### 3.1 Construction

Neutres teintés vers l'accent (teinte 70, chroma ≤ 0.012). Règle 90/10 : l'accent ne couvre jamais plus d'un dixième de l'écran. Rôles d'état à ≥ 30° de teinte de l'accent (succès 150, danger 25).

### 3.2 Tokens

| Token (ui.rs) | OKLCH | sRGB | Rôle |
|---|---|---|---|
| `SIDEBAR` | 0.150 0.006 70 | #0D0B09 | Menu latéral |
| `BG` | 0.170 0.006 70 | #110F0D | Fond de page |
| `FIELD` | 0.135 0.005 70 | #090806 | Champs, puces, piste d'interrupteur |
| `CARD` | 0.205 0.007 70 | #191714 | Cartes, boutons secondaires |
| `CARD_HOVER` | 0.235 0.008 70 | #211D1A | Survol |
| `STROKE` | 0.285 0.009 70 | #2D2925 | Bordures 1 px, séparateurs |
| `OFF` | 0.330 0.010 70 | #393530 | Bordure au survol, interrupteur éteint |
| `TEXT` | 0.950 0.006 80 | #F1EEEA | Texte principal |
| `MUTED` | 0.740 0.012 75 | #AFAAA3 | Texte secondaire, icônes |
| `SUBTLE` | 0.620 0.012 75 | #8A857E | Libellés de section, version, astuces |
| `ACCENT` | 0.800 0.150 68 | #FCA942 | Action principale, élément actif |
| `ACCENT_HOVER` | 0.850 0.115 70 | #FEC077 | Survol de l'accent |
| `ON_ACCENT` | 0.200 0.020 60 | #1D140D | Texte sur l'accent |
| `ACCENT_SOFT` | 0.270 0.045 68 | #35220C | Fond d'un élément sélectionné (avec bordure ACCENT) |
| `GOOD` | 0.780 0.150 150 | #67D283 | Succès, « Prête » |
| `DANGER` | 0.700 0.170 25 | #F66D67 | Erreur, suppression |

Toutes les valeurs sont dans le gamut sRGB.

### 3.3 Contrastes mesurés (WCAG 2.1)

Minimum mesuré sur les 4 surfaces (SIDEBAR, BG, CARD, CARD_HOVER) : TEXT 14.5, MUTED 7.3, SUBTLE 4.6, ACCENT 8.7, GOOD 8.9, DANGER 5.8. ON_ACCENT sur ACCENT 9.4, sur ACCENT_HOVER 11.2. ACCENT sur ACCENT_SOFT 7.9.

Les bordures (STROKE 1.24:1 sur CARD) sont décoratives : un élément interactif se distingue aussi par son texte ou son icône.

### 3.4 Thème clair

Mêmes rôles (`Pal` dans ui.rs : `DARK` / `LIGHT`, accès par `P()`), papier chaud : BG #F7F5F2, SIDEBAR #EFECE7, CARD #FFFFFF, STROKE #DCD7D0, TEXT #1F1B17, MUTED #5E5850, SUBTLE #6B645C, ACCENT #9C5708 (ambre assombri, texte blanc dessus), GOOD #18733C, DANGER #B9342E. Contrastes ≥ 4.4 sur toutes les surfaces. Réglage : Auto (AppsUseLightTheme de Windows), Sombre, Clair. La capture (sélection, barre) reste sombre.

## 4. Formes et composants

- Rayons : contrôles `R_CTRL` 6, cartes `R_CARD` 8, touches 5. Bordures 1 px.
- Bouton principal : fond ACCENT, texte ON_ACCENT. Secondaire : CARD + STROKE, survol CARD_HOVER + OFF.
- Interrupteur : allumé = piste ACCENT, bouton ON_ACCENT ; éteint = piste FIELD bordée OFF, bouton MUTED.
- Raccourcis : toujours dessinés en touches de clavier (`keycaps`), un capuchon par touche, ombre basse de 2 px.
- Sélection (menu, puce, format) : barre ou bordure ACCENT, jamais un aplat d'accent sauf pour le bouton principal et le format choisi.
- Listes plutôt que grilles de cartes : lignes de 56 px, séparateurs internes en retrait de 16 px.
- Capture (sélection, loupe, barre d'outils) : mêmes tokens en COLORREF ; outil actif en ACCENT avec pictogramme ON_ACCENT.

## 5. Implémentation

Direct2D/DirectWrite immédiat dans `src/ui.rs` (constantes en tête de fichier), GDI dans `src/overlay.rs` et `src/toolbar.rs` (COLORREF 0x00BBGGRR). Pas de CSS ni de Tailwind.

## 6. Journal

- 2026-12-06 — 0.8.0 : thème clair, langue FR/EN (textes traduits au dessin via `i18n::tr`).

- 2026-12-06 — Refonte 0.5.1 : abandon du violet/cyan en dégradé et des emoji, passage au graphite chaud + ambre, touches dessinées, textes sur une ligne avec « … ».
