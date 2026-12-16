# SpeakToMe

Un intercom vocal **simple** entre deux ordinateurs du réseau local, sous
**Windows** et **Linux**. Successeur de [DuoVoice](https://github.com/NayxYann/DuoVoice),
réécrit en Rust avec [Slint](https://slint.dev), dans l'esprit de
[LaunchMe](https://github.com/NayxYann/LaunchMe).

> 🚧 Version préliminaire (alpha) : connexion, découverte, favoris, débruitage,
> chiffrement, zone de notification et mises à jour fonctionnent. Les retours
> sur du vrai matériel (micros, cartes son, pare-feu) sont précieux.

## Ce que fait SpeakToMe

- **Voix dans les deux sens en même temps**, directement d'un ordinateur à
  l'autre : aucun serveur, aucun compte.
- **Comme DuoVoice** : on se connecte à un ordinateur et on l'attend ; la voix
  passe dès que l'autre se connecte aussi. De son côté, ton ordinateur apparaît
  avec « veut te parler » : un clic sur **rejoindre** suffit. Pas de sonnerie,
  rien à accepter.
- **Découverte automatique** des ordinateurs SpeakToMe du réseau ; adresse IP à
  la main si besoin (VPN, réseau qui bloque les annonces).
- **Favoris**, et connexion automatique au premier favori présent au démarrage
  (désactivée par défaut).
- **Débruitage RNNoise** réglable, **sans écho** : le défaut de DuoVoice
  (moyenne des deux canaux d'un micro stéréo, voix doublée ou métallique) est
  corrigé. Tu entends l'autre dans les deux oreilles.
- **Chiffrement de bout en bout**, sans rien à configurer, avec un code à
  6 chiffres pour vérifier que personne ne s'est glissé entre vous.
- Choix du micro et de la sortie (même pendant une conversation), volume reçu
  jusqu'à 200 %, micro coupé, latence en direct.
- Zone de notification, démarrage avec le système, instance unique.
- **Mises à jour en un clic** depuis les Releases GitHub (somme SHA-256 vérifiée).
- Français et anglais.

Le détail est dans le [cahier des charges](docs/cahier-des-charges.md).

## Installer

Télécharge la dernière version dans les [Releases](https://github.com/NayxYann/SpeakToMe/releases) :

- **Windows** : `SpeakToMe-<version>-windows-setup.exe`. L'exécutable n'est pas signé :
  au premier lancement, Windows SmartScreen peut afficher un avertissement
  (« Informations complémentaires » › « Exécuter quand même »). Au premier
  démarrage, autorise SpeakToMe sur les **réseaux privés** quand le pare-feu le demande.
- **Linux** : `SpeakToMe-<version>-x86_64.AppImage`, à rendre exécutable (`chmod +x`).
  Fonctionne avec PipeWire et PulseAudio (ALSA en secours), sous X11 et Wayland,
  KDE, GNOME, XFCE… L'icône de notification demande un bureau compatible
  StatusNotifier (sous GNOME : extension AppIndicator) ; sans elle, la fenêtre
  reste utilisable et la fermer quitte SpeakToMe.

Installe SpeakToMe sur les deux ordinateurs. Un ordinateur Windows et un
ordinateur Linux se parlent sans problème.

## Réseau

| Port | Rôle |
|---|---|
| UDP 39481 | annonces sur le réseau local |
| UDP 39482 | connexion et voix (chiffrée) |

Si l'autre ordinateur n'apparaît pas, autorise SpeakToMe (ou ces deux ports)
sur les réseaux privés dans le pare-feu, ou ajoute son adresse IP à la main.
SpeakToMe n'est pas compatible avec DuoVoice 1.x (nouveau protocole, chiffré).

## Compiler

```sh
# Linux : dépendances de Slint et d'ALSA
sudo apt install libfontconfig1-dev libxkbcommon-dev libwayland-dev libasound2-dev
cargo run -p speaktome                  # normal
cargo run -p speaktome -- --demo        # interface avec des ordinateurs fictifs
cargo run -p speaktome -- --demo=talking
```

## Raccourcis

| Touche | Action |
|---|---|
| `Entrée` | se connecter à l'ordinateur choisi |
| double-clic | se connecter à un ordinateur de la liste |
| `ctrl m` | couper ou rétablir le micro |
| `ctrl d` | se déconnecter |
| `ctrl ,` | paramètres |
| `Échap` | fermer une fenêtre, un menu |

## Licence

SpeakToMe est distribué sous licence [GPL-3.0-or-later](LICENSE).
Police JetBrains Mono : SIL Open Font License (`assets/fonts/OFL.txt`).
Icônes : [Lucide](https://lucide.dev) (ISC, `assets/icons/ui/LICENSE-lucide.txt`).
Débruitage : [nnnoiseless](https://github.com/jneem/nnnoiseless), portage de RNNoise (BSD-3-Clause).
