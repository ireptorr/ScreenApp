# Capt

Outil de capture d'écran ultra léger pour Windows 10/11, inspiré de ShareX mais volontairement minimal.

- Un seul `.exe` d'environ 360 Ko, aucune dépendance, aucune installation.
- Rust + API Win32/GDI natives, sans framework graphique.
- Rien à l'écran : juste une icône dans la zone de notification.

## Utilisation

| Action | Raccourci |
|---|---|
| Capturer une zone | `Impr. écran`, ou clic gauche sur l'icône |
| Capturer l'écran entier (tous les moniteurs) | `Ctrl` + `Impr. écran` |
| Annuler une sélection | `Échap` ou clic droit |

Chaque capture est :
1. copiée dans le presse-papiers (formats image classique et PNG, collable partout) ;
2. enregistrée en PNG dans `Images\Captures`.

Une notification confirme la capture ; cliquer dessus ouvre l'image.

Clic droit sur l'icône : capturer, ouvrir le dossier des captures, lancer au démarrage de Windows, quitter.

### Windows 11 : la touche Impr. écran ouvre l'Outil Capture ?

Désactive *Paramètres > Accessibilité > Clavier > Utiliser la touche Impr. écran pour ouvrir la capture d'écran*, puis relance Capt.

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
