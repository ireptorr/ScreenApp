# ScreenApp

Outil de capture d'écran ultra léger pour Windows 10/11, inspiré de ShareX mais volontairement minimal.

- Un `.exe` d'environ 700 Ko et un installateur de 540 Ko (par utilisateur, sans droits admin).
- Rust + API Windows natives (Win32, Direct2D, DXGI, WinHTTP), sans framework graphique.
- La fenêtre de l'app n'existe que lorsqu'elle est ouverte : fermée, ScreenApp reste dans la zone de notification avec quelques Mo de RAM.
- Rien à l'écran : juste une icône dans la zone de notification. 0 % de CPU au repos.

<p align="center"><img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/accueil.png" width="720"></p>

## Installation

Lance `ScreenApp-Setup-x.y.z.exe` : l'app s'installe dans `%LOCALAPPDATA%\Programs\ScreenApp`, avec un raccourci dans le Menu Démarrer (et sur le Bureau si coché), le lancement au démarrage en option, et une désinstallation dans *Paramètres > Applications*.
Les réglages vivent dans `%APPDATA%\ScreenApp\config.ini` et survivent aux mises à jour. Le journal de diagnostic est dans le même dossier (`screenapp.log`).

Construire l'installateur (Linux) : `sudo apt install nsis`, puis `cd installer && makensis -DVERSION=0.5.1 screenapp.nsi` (résultat dans `dist/`).

## Fenêtre de l'app

Menu latéral : Accueil (captures en un clic), Capture (enregistrer sur le PC ou presse-papiers seul, dossier, outils de dessin, notifications, démarrage), Raccourcis (clique puis appuie sur la touche voulue), Envoi en ligne, Historique (dernières captures et liens), À propos.
Fermer la fenêtre (croix) laisse ScreenApp active dans la zone de notification ; un clic gauche sur l'icône lance une capture de zone, le clic droit > Ouvrir ScreenApp rouvre la fenêtre.

## Utilisation

| Action | Par défaut |
|---|---|
| Capturer une zone (copiée dès la sélection) | `Impr. écran` |
| Dessiner (barre d'outils affichée dès l'appui) | `1` à `6`, puis `S` pour revenir à la sélection |
| Capturer tout l'écran avec les dessins | `Entrée` |
| Capturer l'écran entier (tous les moniteurs) | `Ctrl` + `Impr. écran` |
| Capturer la fenêtre active | `Alt` + `Impr. écran` |
| GIF animé : choisir une zone, puis appuyer de nouveau pour arrêter (30 s max) | `Maj` + `Impr. écran` |
| Copier la couleur sous le curseur (loupe pendant la sélection) | `C` |
| Annuler | `Échap` ou clic droit |

### Outils de dessin (Maj en relâchant, ou réglage « Toujours ouvrir le dessin »)

| Outil | Touche |
|---|---|
| Rectangle, flèche, crayon, texte, surligneur, flou | `1` à `6` |
| Changer de couleur | `C` |
| Épaisseur / taille | molette |
| Annuler le dernier trait | `Ctrl+Z` |
| Valider | `Entrée`, `Ctrl+C`, double-clic ou ✓ |
| Revenir à la sélection | clic droit |

Chaque capture est copiée dans le presse-papiers, puis enregistrée (PNG, JPG ou BMP) et/ou envoyée selon les réglages. Options : son, curseur visible, icônes du bureau masquées.

### Hébergeurs

Une destination par type (images, fichiers et vidéos, texte), un bouton **Tester** pour chacune, et l'import d'hébergeurs personnalisés au format **.sxcu** (le format de config que la plupart des hébergeurs fournissent pour ShareX) : bouton ou glisser-déposer dans la fenêtre. Fichiers stockés dans `%APPDATA%\\ScreenApp\\uploaders`.

### Publier une version

Monter la version (Cargo.toml, res/screenapp.rc, res/screenapp.manifest, installer/screenapp.nsi), écrire `docs/releases/vX.Y.Z.md`, pousser sur `main`. L'action *Release* crée le tag et la release avec les notes, les captures de l'app et l'installateur. L'app la propose ensuite via son bouton Mise à jour.

### Clic droit sur un fichier dans l'Explorateur

« Envoyer avec ScreenApp » envoie le fichier vers la destination choisie dans l'app pour son type (image, texte ou fichier), et copie le lien. Sous Windows 11 : « Afficher plus d'options ».

### Envoyer vers… (clic droit sur l'icône)

- Dernière capture → Imgur (si un Client ID est réglé), Catbox, Litterbox (72 h)
- Un fichier ou une vidéo → Catbox (200 Mo max) ou Litterbox (1 Go max, 72 h)
- Texte du presse-papiers → paste.rs

Le lien est copié dans le presse-papiers à la fin de l'envoi.

Imgur demande un *Client ID* gratuit : https://api.imgur.com/oauth2/addclient (autorisation anonyme, sans callback).

## Capture par-dessus les jeux

- L'image est lue par **DXGI Desktop Duplication**, directement à la sortie du GPU : les jeux DirectX/Vulkan/OpenGL en plein écran ou en fenêtré ne donnent plus d'écran noir. GDI ne sert que de secours.
- Les raccourcis passent par un **hook clavier bas niveau** sur un thread dédié : la touche est vue avant le jeu (et avant l'Outil Capture de Windows), puis avalée.
- Limites honnêtes :
  - un jeu lancé **en administrateur** ne laisse pas passer les touches vers une app normale : lance alors ScreenApp en administrateur aussi ;
  - les vieux jeux en **plein écran exclusif** (DirectX 9 surtout) peuvent se minimiser quand la sélection de zone s'ouvre ; l'image est déjà figée donc la capture marche, et `Ctrl+Impr. écran` (écran entier) ne vole jamais le focus ;
  - le **contenu protégé** (Netflix, etc.) reste noir, et certains anti-triche peuvent bloquer la capture : c'est voulu par Windows / l'éditeur et ne se contourne pas.

## Compiler

Sous Windows :

```
cargo build --release
```

Depuis Linux (cross-compilation) :

```
rustup target add x86_64-pc-windows-gnu
sudo apt install gcc-mingw-w64-x86-64
cargo build --release   # la cible est fixée dans .cargo/config.toml
```

Le binaire est dans `target/x86_64-pc-windows-gnu/release/ScreenApp.exe`.
Sous Windows avec la chaîne MSVC, retire la section `[build]` de `.cargo/config.toml`.
