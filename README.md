# Capt

Outil de capture d'écran ultra léger pour Windows 10/11, inspiré de ShareX mais volontairement minimal.

- Un seul `.exe` d'environ 430 Ko, aucune dépendance, aucune installation.
- Rust + API Windows natives (Win32/GDI, DXGI, WinHTTP), sans framework graphique.
- Rien à l'écran : juste une icône dans la zone de notification. 0 % de CPU au repos.

## Premier lancement

Une fenêtre de bienvenue demande :
- s'il faut **enregistrer les captures sur le PC** et dans quel dossier (décoché = presse-papiers seulement) ;
- les **raccourcis clavier** (zone et écran entier) ;
- si les outils de dessin s'ouvrent après la sélection, si une notification s'affiche ;
- un **hébergement automatique** éventuel (Imgur, Catbox, Litterbox) : le lien est alors copié après l'envoi ;
- le lancement au démarrage de Windows.

Tout reste modifiable : clic droit sur l'icône > **Paramètres…**
Les réglages sont dans `%APPDATA%\Capt\config.ini`.

## Utilisation

| Action | Par défaut |
|---|---|
| Capturer une zone | `Impr. écran`, ou clic gauche sur l'icône |
| Capturer l'écran entier (tous les moniteurs) | `Ctrl` + `Impr. écran` |
| Annuler | `Échap` ou clic droit |

### Outils de dessin (après la sélection)

| Outil | Touche |
|---|---|
| Rectangle, flèche, crayon, texte, surligneur, flou | `1` à `6` |
| Changer de couleur | `C` |
| Épaisseur / taille | molette |
| Annuler le dernier trait | `Ctrl+Z` |
| Valider | `Entrée`, `Ctrl+C`, double-clic ou ✓ |
| Revenir à la sélection | clic droit |

Chaque capture est copiée dans le presse-papiers (image classique + PNG), puis enregistrée et/ou envoyée selon les réglages.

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
  - un jeu lancé **en administrateur** ne laisse pas passer les touches vers une app normale : lance alors Capt en administrateur aussi ;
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

Le binaire est dans `target/x86_64-pc-windows-gnu/release/capt.exe`.
Sous Windows avec la chaîne MSVC, retire la section `[build]` de `.cargo/config.toml`.
