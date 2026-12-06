<p align="center">
  <img src="docs/assets/banner.fr.svg" alt="ScreenApp : capturer, annoter et partager en une touche" width="100%">
</p>

<p align="center">
  <a href="https://github.com/ireptorr/ScreenApp/releases/latest"><img alt="Dernière version" src="https://img.shields.io/github/v/release/ireptorr/ScreenApp?style=flat-square&label=version&color=FCA942&labelColor=191714"></a>
  <a href="https://github.com/ireptorr/ScreenApp/releases"><img alt="Téléchargements" src="https://img.shields.io/github/downloads/ireptorr/ScreenApp/total?style=flat-square&label=t%C3%A9l%C3%A9chargements&color=FCA942&labelColor=191714"></a>
  <img alt="Windows 10 et 11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-F1EEEA?style=flat-square&labelColor=191714">
  <img alt="Écrit en Rust" src="https://img.shields.io/badge/%C3%A9crit%20en-Rust-F1EEEA?style=flat-square&labelColor=191714">
</p>

<p align="center">
  <a href="README.md">English</a> · <b>Français</b>
</p>

<p align="center">
  <a href="https://github.com/ireptorr/ScreenApp/releases/latest"><b>Télécharger pour Windows</b></a>
</p>

---

ScreenApp est un outil de capture d'écran pour Windows qui ne se fait pas remarquer. Une touche, tu dessines sur l'écran, tu choisis la zone : la capture est copiée, enregistrée et, si tu veux, envoyée en ligne avec le lien dans ton presse-papiers. Toute l'app tient dans un seul exécutable de moins de 1 Mo, à 0 % de processeur au repos dans la zone de notification.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="https://github.com/ireptorr/ScreenApp/releases/latest/download/home-fr-light.png">
    <img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/home-fr-dark.png" alt="Accueil de ScreenApp" width="760">
  </picture>
</p>

## Fonctionnalités

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/capture.svg" width="40" align="left">&nbsp;<b>Tout capturer</b><br>
      &nbsp;Une zone, l'écran entier sur tous les moniteurs, la fenêtre active ou un GIF animé.
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/draw.svg" width="40" align="left">&nbsp;<b>Dessiner avant de capturer</b><br>
      &nbsp;Flèche, texte, surligneur, flou… avec palette, champ hexa et pipette.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/share.svg" width="40" align="left">&nbsp;<b>Partager en une fois</b><br>
      &nbsp;Envoi automatique, lien dans le presse-papiers, aperçu dans la notification.
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/explorer.svg" width="40" align="left">&nbsp;<b>Envoyer depuis l'Explorateur</b><br>
      &nbsp;Clic droit sur un fichier, <i>Envoyer avec ScreenApp</i>.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/game.svg" width="40" align="left">&nbsp;<b>Par-dessus les jeux</b><br>
      &nbsp;L'image vient directement de la carte graphique : fini les captures noires.
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/history.svg" width="40" align="left">&nbsp;<b>Tout retrouver</b><br>
      &nbsp;Historique avec miniatures, visionneuse intégrée, zoom, retouche et suppression.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/keyboard.svg" width="40" align="left">&nbsp;<b>Tes raccourcis</b><br>
      &nbsp;Tout se change, Impr. écran compris. Annote avec les touches 1 à 6.
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/lock.svg" width="40" align="left">&nbsp;<b>Privé par défaut</b><br>
      &nbsp;Les envois anonymes sont visibles seulement avec le lien, jamais listés.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/theme.svg" width="40" align="left">&nbsp;<b>Sombre ou clair, FR ou EN</b><br>
      &nbsp;Suit Windows par défaut, modifiable à tout moment.
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/update.svg" width="40" align="left">&nbsp;<b>Toujours à jour</b><br>
      &nbsp;Un clic dans l'app installe la nouvelle version.
    </td>
  </tr>
</table>

<details>
<summary><b>Plus de détails</b></summary>

**Capturer**
- Une zone, l'écran entier (tous les moniteurs) ou la fenêtre active, chacun avec son raccourci.
- La barre de dessin s'affiche dès l'appui : tu annotes d'abord, puis tu sélectionnes la zone à capturer.
- Enregistrement d'un GIF animé sur n'importe quelle zone.
- Marche par-dessus les jeux : l'image est lue directement sur la carte graphique (DXGI), donc les jeux DirectX, Vulkan et OpenGL en plein écran ne sortent pas en noir.
- Loupe avec la couleur du pixel sous le curseur, que `C` copie.

**Annoter**
- Rectangle, flèche, crayon, texte, surligneur et flou.
- Palette de couleurs intégrée avec couleurs récentes, sélecteur teinte/saturation, saisie hexadécimale et pipette.
- `Ctrl+Z` pour annuler, molette pour l'épaisseur.

**Partager**
- Envoi automatique après chaque capture, lien copié dans le presse-papiers.
- Images : Catbox, Litterbox (supprimé après 72 h), ImgBB avec ta clé gratuite (aperçu sur Discord), Imgur. Fichiers : Gofile, qui garde le nom du fichier. Texte : dpaste.com.
- Tes propres hébergeurs avec les fichiers `.sxcu` (format ShareX).
- Clic droit sur n'importe quel fichier dans l'Explorateur : **Envoyer avec ScreenApp**.
- Progression de l'envoi dans l'icône de la zone de notification, une seule notification à la fin, avec un aperçu.
- Les envois anonymes sont visibles seulement avec le lien : ils n'apparaissent dans aucune liste publique.

**Et aussi**
- Historique avec miniatures, visionneuse intégrée avec zoom et retouche.
- Captures rangées par mois (`Captures\12-2026\`…), en PNG, JPG ou BMP.
- Tous les raccourcis se changent, y compris `Impr. écran`, que ScreenApp reprend à Windows.
- Français et anglais, thème sombre et clair, qui suivent Windows par défaut.
- Mises à jour en un clic depuis l'app.

</details>

## Captures d'écran

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="https://github.com/ireptorr/ScreenApp/releases/latest/download/capture-fr-light.png">
    <img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/capture-fr-dark.png" alt="Réglages de capture" width="760">
  </picture>
</p>
<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="https://github.com/ireptorr/ScreenApp/releases/latest/download/shortcuts-fr-light.png">
    <img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/shortcuts-fr-dark.png" alt="Raccourcis clavier" width="760">
  </picture>
</p>
<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="https://github.com/ireptorr/ScreenApp/releases/latest/download/upload-fr-light.png">
    <img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/upload-fr-dark.png" alt="Envoi en ligne" width="760">
  </picture>
</p>
<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="https://github.com/ireptorr/ScreenApp/releases/latest/download/history-fr-light.png">
    <img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/history-fr-dark.png" alt="Historique" width="760">
  </picture>
</p>
<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="https://github.com/ireptorr/ScreenApp/releases/latest/download/viewer-fr-light.png">
    <img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/viewer-fr-dark.png" alt="Visionneuse intégrée" width="760">
  </picture>
</p>

<sub>Les captures suivent le thème de ton GitHub (sombre ou clair).</sub>

## Installation

1. Télécharge **ScreenApp-Setup-x.y.z.exe** dans la [dernière version](https://github.com/ireptorr/ScreenApp/releases/latest).
2. Lance-le. Pas besoin de droits administrateur : ScreenApp s'installe pour ton compte seulement, dans `%LOCALAPPDATA%\Programs\ScreenApp`.
3. Une courte visite guidée te montre l'essentiel, puis ScreenApp se range dans la zone de notification.

Pour désinstaller : *Paramètres > Applications*, comme n'importe quelle app. Réglages, historique et journal sont dans `%APPDATA%\ScreenApp`.

## Raccourcis par défaut

| Action | Touches |
|---|---|
| Capturer une zone | <kbd>Impr. écran</kbd> |
| Capturer l'écran entier | <kbd>Ctrl</kbd> + <kbd>Impr. écran</kbd> |
| Capturer la fenêtre active | <kbd>Alt</kbd> + <kbd>Impr. écran</kbd> |
| Enregistrer un GIF (appuie de nouveau pour arrêter) | <kbd>Maj</kbd> + <kbd>Impr. écran</kbd> |
| Outils de dessin | <kbd>1</kbd> à <kbd>6</kbd>, <kbd>S</kbd> pour revenir à la sélection |
| Capturer tout l'écran avec tes dessins | <kbd>Entrée</kbd> |
| Annuler | <kbd>Échap</kbd>, clic droit, ou le raccourci une 2e fois |

Un clic gauche sur l'icône lance aussi une capture de zone. Le clic droit donne accès à tout le reste.

## Bon à savoir

- Un jeu lancé **en administrateur** ne laisse pas passer ses touches vers une app normale : lance alors ScreenApp en administrateur aussi.
- Les vieux jeux en **plein écran exclusif** (DirectX 9 surtout) peuvent se réduire quand la sélection s'ouvre. L'image est déjà figée, donc la capture marche quand même, et la capture d'écran entier ne vole jamais le focus.
- Le **contenu protégé** (plateformes de streaming, certains anti-triche) reste noir : c'est imposé par Windows et l'éditeur.

## Compiler

```sh
rustup target add x86_64-pc-windows-gnu
sudo apt install gcc-mingw-w64-x86-64 nsis   # cross-compilation depuis Linux
cargo build --release
cd installer && makensis screenapp.nsi        # installateur dans dist/
```

Sous Windows avec la chaîne MSVC, `cargo build --release` suffit une fois la section `[build]` de `.cargo/config.toml` retirée. Chaque push sur `main` avec une nouvelle version dans `Cargo.toml` construit l'installateur, prend les captures sur Windows et publie la version automatiquement.

<p align="center"><sub>Fait avec soin, une touche à la fois.</sub></p>
