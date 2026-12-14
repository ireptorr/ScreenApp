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
- Échelle (DIP) : titre 24 semi-gras, corps 13.5, petit 12, libellé de section 11 semi-gras en capitales, touches 12 semi-gras.
- Un seul niveau sous le titre de page : le libellé de section (`section()`). Pas de sous-titre h2 dans une page.
- Aucun texte tronqué : chaque mise en page est dimensionnée pour que ses textes tiennent en entier, en FR comme en EN, à la taille minimale de la fenêtre. Le « … » de DirectWrite n'est qu'un filet de sécurité pour les données de l'utilisateur (chemins, noms de fichiers). Le « … » d'un bouton signale qu'il ouvre une fenêtre (« Changer… »), jamais une description. Les paragraphes utilisent les formats `*_wrap` explicitement.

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
| `OFF` | 0.330 0.010 70 | #393530 | Bordure au survol |
| `TRACK` | 0.530 0.011 73 | #706B65 | Bordure d'un interrupteur éteint (≥ 3:1) |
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

Les bordures (STROKE 1.24:1 sur CARD) sont décoratives : un élément interactif se distingue aussi par son texte ou son icône. Exception : l'interrupteur éteint n'a pas de texte, sa bordure TRACK fait donc au moins 3:1 sur toutes les surfaces (WCAG 1.4.11), 3.2 sur CARD_HOVER en sombre, 3.1 sur SIDEBAR en clair.

### 3.4 Thème clair

Mêmes rôles (`Pal` dans ui.rs : `DARK` / `LIGHT`, accès par `P()`), papier chaud : BG #F7F5F2, SIDEBAR #EFECE7, CARD #FFFFFF, STROKE #DCD7D0, TRACK #8C857C, TEXT #1F1B17, MUTED #5E5850, SUBTLE #6B645C, ACCENT #904F06 (ambre assombri, texte blanc dessus, survol #7E4504), GOOD #18733C, DANGER #B9342E. Contrastes ≥ 4.6 sur toutes les surfaces, survols compris (ACCENT 5.0 sur NAV_HOVER, 5.1 sur SOFT_HOVER ; blanc sur ACCENT 6.4). Réglage : Auto (AppsUseLightTheme de Windows), Sombre, Clair. La capture (sélection, barre) reste sombre.

## 4. Formes et composants

- Rayons : contrôles `R_CTRL` 6, cartes `R_CARD` 8, touches 5. Bordures 1 px.
- Bouton principal : fond ACCENT, texte ON_ACCENT. Secondaire : CARD + STROKE, survol CARD_HOVER + OFF.
- Interrupteur : allumé = piste ACCENT, bouton ON_ACCENT ; éteint = piste FIELD bordée TRACK, bouton MUTED.
- Action qui ferme ou retire (Quitter) : bouton secondaire, bordure et texte DANGER au survol seulement.
- Raccourcis : toujours dessinés en touches de clavier (`keycaps`), un capuchon par touche, ombre basse de 2 px.
- Sélection (menu, puce, format) : barre ou bordure ACCENT, jamais un aplat d'accent sauf pour le bouton principal et le format choisi.
- Listes plutôt que grilles de cartes : lignes de 56 px, séparateurs internes en retrait de 16 px. Si la hauteur manque, une seule carte à deux colonnes séparées par un trait vertical, jamais plusieurs petites cartes.
- Mise en page : le contenu commence à `CONTENT_Y` (108) sur toutes les pages ; un groupe de réglages = un libellé de section + une carte. Dans une liste, un bouton absent laisse son emplacement vide pour garder les colonnes alignées.
- Capture (sélection, loupe, barre d'outils) : mêmes tokens en COLORREF, définis une seule fois en tête de `src/overlay.rs` et réutilisés par `src/toolbar.rs`. Outil actif = fond ACCENT_SOFT bordé ACCENT, pictogramme ACCENT ; seul « Capturer » (✓) est un aplat ACCENT. Pictogrammes monochromes (Segoe MDL2 Assets ou tracés), jamais de couleur propre.

## 5. Implémentation

Direct2D/DirectWrite immédiat dans `src/ui.rs` (constantes en tête de fichier), GDI dans `src/overlay.rs` et `src/toolbar.rs` (COLORREF 0x00BBGGRR). Pas de CSS ni de Tailwind.

## 6. Journal

- 2026-12-14 — Audit UI : ambre clair assombri (#904F06), token TRACK pour l'interrupteur éteint, page Capture en une seule carte à deux colonnes, libellés de section partout (fin du h2), `CONTENT_Y` commun, colonnes fixes dans l'Historique, barre de capture à un seul aplat ambre, plus de couleurs en dur dans la capture, touches de la capture dessinées sur l'Accueil, règle « jamais tronqué ».

- 2026-12-06 — 0.8.0 : thème clair, langue FR/EN (textes traduits au dessin via `i18n::tr`).

- 2026-12-06 — Refonte 0.5.1 : abandon du violet/cyan en dégradé et des emoji, passage au graphite chaud + ambre, touches dessinées, textes sur une ligne avec « … ».
