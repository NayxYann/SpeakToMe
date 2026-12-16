# Journal des versions

Toutes les évolutions notables de SpeakToMe sont décrites ici.
Format inspiré de [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/),
numérotation [SemVer](https://semver.org/lang/fr/). Les notes de chaque Release
GitHub sont tirées de ce fichier.

## [Non publié]

## [0.1.0-alpha.1] — 2026-12-16 · Fondations

Première version de SpeakToMe, successeur de DuoVoice, réécrit entièrement en
Rust avec Slint (plus de WebView), même application sous Windows et Linux.

### Ajouté

- **Conversation comme dans DuoVoice** : on se connecte à un ordinateur et on
  l'attend ; la voix passe dès que l'autre se connecte aussi. De son côté,
  l'ordinateur qui l'attend s'affiche avec « veut te parler » et se rejoint en
  un clic. Si l'autre se déconnecte, on l'attend de nouveau.
- **Découverte** des ordinateurs SpeakToMe sur chaque carte réseau, adresse IP
  à la main (réseau local, VPN), **favoris**.
- **Connexion automatique** au premier favori présent au démarrage
  (désactivée par défaut, mêmes règles que DuoVoice 1.4.8).
- **Chiffrement de bout en bout** (X25519, ChaCha20-Poly1305) avec code de
  vérification à 6 chiffres ; micro jamais envoyé avant que l'autre se connecte.
- **Débruitage RNNoise** avec intensité réglable.
- Choix du micro et de la sortie, même pendant une conversation ; volume reçu
  jusqu'à 200 % ; micro coupé ; vumètres ; latence en direct.
- Rééchantillonnage intégré : un micro ou une sortie sans 48 kHz fonctionne.
- Zone de notification (Windows ; Linux via StatusNotifierItem), démarrage avec
  le système, instance unique, journal de diagnostic.
- **Mises à jour** depuis les Releases GitHub : bandeau, somme SHA-256 vérifiée,
  installation en un clic (installeur Windows, AppImage Linux).
- Interface en français et en anglais, petite fenêtre, style de LaunchMe.

### Corrigé (par rapport à DuoVoice)

- **Écho stéréo** : un micro stéréo n'est plus ramené en mono par la moyenne de
  ses deux canaux (voix doublée, métallique ou presque annulée sur les micros
  de portable et de webcam). SpeakToMe garde le canal le plus fort, et tu
  entends l'autre dans les deux oreilles.
- Le son d'origine mélangé au son débruité est aligné à l'échantillon près sur
  le retard de RNNoise (10 ms) : pas de voix en double.
- Sous Linux, les sources « moniteur » (le son des haut-parleurs) ne sont plus
  proposées comme micro.
- Sortie audio avec un tampon de 10 ms (PulseAudio en mettait 2 s par défaut).

### Retiré (par rapport à DuoVoice)

- Choix de version installée, thèmes multiples (une couleur d'accent, comme
  LaunchMe), menus personnalisés de la zone de notification, espagnol et allemand.
