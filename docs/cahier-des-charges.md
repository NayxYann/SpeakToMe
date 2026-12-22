# SpeakToMe — cahier des charges

> Document de référence du projet. Il rassemble toutes les décisions prises.
> Toute évolution du comportement de l'application doit d'abord être reportée ici.

---

## 1. Vision

SpeakToMe est un **intercom vocal** entre deux ordinateurs du même réseau
local, sous Windows et Linux : on parle et on écoute en même temps, sans
serveur, sans compte. Il succède à DuoVoice (même auteur), dont il reprend les
fonctions et l'esprit « toujours prêt », **pas le code**. L'organisation du
dépôt, la sécurité, l'interface et le système de mise à jour sont ceux de
LaunchMe.

Pourquoi repartir de zéro : DuoVoice utilisait Tauri et une WebView, avait une
édition Linux séparée et un défaut d'écho avec les micros stéréo. DualVoice
(tentative précédente, egui) ne correspondait pas à ce qui était voulu.

## 2. Choix techniques

| Sujet | Décision |
|---|---|
| Langage | Rust (édition 2024) |
| Interface | Slint, même interface sous Windows et Linux |
| Audio | cpal : WASAPI (Windows) ; PulseAudio/PipeWire puis ALSA (Linux) |
| Débruitage | RNNoise (crate `nnnoiseless`, Rust pur) |
| Transport | UDP, PCM 16 bits mono 48 kHz, trames de 10 ms |
| Chiffrement | X25519 éphémère, HKDF-SHA256, ChaCha20-Poly1305 |
| Réglages | fichier JSON (écriture atomique) |
| Langues | français et anglais (traductions Slint embarquées, `@tr`) |
| Police | JetBrains Mono embarquée (OFL) |
| Distribution | installeur Windows (Inno Setup, sans droits administrateur), AppImage Linux |
| Signature Windows | non pour l'instant (avertissement SmartScreen accepté) |
| Licence | GPL-3.0-or-later, dépôt public |
| Mises à jour | Releases GitHub, bandeau « nouvelle version » + installation en un clic |
| Versions | SemVer, préliminaires `-alpha.N` / `-beta.N` (première : `0.1.0-alpha.1`) |

Structure du code :

- `crates/speaktome-core` : protocole, chiffrement, tampon de lecture,
  traitement du son, découverte, connexion automatique, réglages, mises à jour.
  Testable sans fenêtre ni carte son.
- `crates/speaktome` : fenêtre Slint, moteur audio, réseau, zone de
  notification, intégration au système.

## 3. Connexion (comme DuoVoice)

- **Se connecter** à un ordinateur (clic sur « se connecter », double-clic,
  `Entrée`, menu de notification) : on l'attend, sans limite de temps.
- La voix passe dans les deux sens **dès que l'autre se connecte aussi**.
- L'ordinateur qui nous attend apparaît en tête de la liste avec « veut te
  parler · rejoindre » (point qui pulse) ; un clic sur **rejoindre** établit
  aussitôt la conversation. Pas de sonnerie, rien à accepter ou refuser.
- **Se déconnecter** : l'autre repasse en attente de nous (il reste connecté de
  son côté), comme dans DuoVoice.
- Plus rien reçu pendant 8 s : retour à l'attente.
- Une seule conversation à la fois ; se connecter à un autre ordinateur
  déconnecte du précédent.
- **Connexion automatique au démarrage** (désactivée par défaut) : un favori
  déjà connecté à nous est rejoint en priorité (même si l'on attendait un autre
  favori) ; sinon premier favori présent sur le réseau dans l'ordre d'ajout, au plus trois essais par
  adresse (5 s puis 15 s) ; toute action manuelle la désarme ; une conversation
  établie aussi. Si les deux ordinateurs ont l'option, ils se retrouvent seuls.

## 4. Réseau et protocole

- Annonces UDP 39481 toutes les 2 s, en diffusion générale **et** sur l'adresse
  de diffusion de chaque carte réseau (Windows n'utilise sinon qu'une carte).
  Un ordinateur non entendu depuis 6 s disparaît de la liste.
- Connexion et voix sur UDP 39482. En-tête `STM1`, puis : `Announce`,
  `Hello` (nom + clé publique éphémère, répété chaque seconde en attente),
  `Leave`, `Secure` (tout le reste, chiffré : voix, silence micro coupé,
  déconnexion, mesures de latence).
- Les deux côtés dérivent la même session sans rôle convenu (la plus petite clé
  publique tient le rôle « a ») ; chaque sens a sa clé ; le numéro de paquet
  sert de nonce ; l'en-tête est authentifié ; fenêtre anti-rejeu de 128.
- Code de vérification à 6 chiffres affiché pendant la conversation.
- Adresse IP à la main : réseaux privés, liens locaux et 100.64.0.0/10 (VPN de
  type Tailscale). Ajoutée aux favoris.
- Pas de compatibilité avec DuoVoice 1.x.

## 5. Audio

- Micro : le **canal le plus fort** d'un micro stéréo, jamais la moyenne
  (correction de l'écho stéréo, voir `pieges-audio.md`). Aucun réglage.
- Sortie : la voix reçue est jouée à l'identique dans les deux oreilles.
- 48 kHz partout si le périphérique le permet, sinon rééchantillonnage intégré.
- Tampons de 10 ms ; micro rouvert avec le tampon du pilote s'il ne suit pas.
- Débruitage RNNoise (activé, « équilibré » 65 %) ; le son d'origine est retardé de 10 ms
  pour un mélange sans voix en double.
- Tampon de lecture adaptatif 40 à 180 ms ; pertes courtes masquées.
- Volume reçu 0–100 % (jusqu'à 200 % en option), aimanté sur 100 %.
- Micro coupé : un paquet « silence » toutes les 250 ms garde la conversation.
- Changer de micro ou de sortie pendant une conversation : sans déconnexion.
- Sources « moniteur » de Linux non proposées.

## 6. Interface

- Style LaunchMe : thème sombre, police à chasse fixe, panneaux encadrés avec
  leur nom posé sur la bordure, une couleur d'accent (lavande par défaut).
- **Petite fenêtre** (900 × 640, minimum 820 × 600) : c'est un petit outil ;
  rien ne doit se chevaucher à la taille minimale.
- Thème **système, clair ou sombre** et couleur d'accent proposée ou libre,
  comme LaunchMe 1.0 (toutes les couleurs passent par `Theme`).
- Barre de gauche : *réseau* (invitations d'abord, puis ordinateurs présents),
  *favoris* (présent / absent), champ « ajouter une adresse IP ».
- À droite : *ce pc* (nom sur le réseau, ⟳ mises à jour, menu ☰ comme
  LaunchMe : paramètres, journal, à propos, quitter),
  *connexion* / *conversation* (selon l'état), *son* (micro, sortie, vumètres,
  débruitage avec préréglages faible 30 % / équilibré 65 % / fort 90 %,
  volume et « jusqu'à 200 % » ; listes relues à l'ouverture).
- **Un élément = un visuel** (règle de LaunchMe 1.0.2) : une action a un seul
  bouton, le même dans tous les états (micro, se déconnecter, étoile des
  favoris) ; un seul champ, une seule pastille, une seule entrée de menu, un
  seul fond assombri ; le rouge seulement dans un menu, pour quitter ou retirer.
- Barre d'état : message, « chiffré », nombre d'ordinateurs, version.
- Paramètres : général (démarrage, fenêtre ✕, langue, mises à jour), connexion
  et son, apparence, raccourcis, à propos. Enregistrement immédiat.

## 7. Intégration au système

- Zone de notification : clic = afficher / cacher ; menu = rejoindre / se
  connecter (favoris et ordinateurs présents), micro, se déconnecter, quitter.
- ✕ de la fenêtre : cache dans la notification (par défaut) ou quitte.
- Démarrage avec le système : fenêtre, réduite ou notification.
- Instance unique : un second lancement montre la fenêtre.
- Journal `speaktome.log` (1 Mo au plus, puis `.old`) dans le dossier des données :
  `%APPDATA%\SpeakToMe` (Windows), `~/.local/share/speaktome` (Linux).

## 8. Retiré par rapport à DuoVoice

Choix de version installée, thèmes multiples, menus personnalisés de la zone de
notification, mises en page KDE / GNOME distinctes, espagnol et allemand,
acceptation / refus d'appel.

## Ordinateurs et désinstallation (1.1.1)

- Clic droit sur un ordinateur : se connecter / rejoindre, personnaliser,
  favori, oublier. Apparence par adresse (`looks` des réglages) : nom affiché,
  icône (12 proposées), couleur (palette d'accent) ; « oublier » efface le
  favori et l'apparence.
- Paramètres › à propos › désinstaller : Windows lance `unins000.exe /SILENT`
  (repère `desinstallation-complete` pour tout supprimer, lu par
  l'installeur) ; Linux supprime l'AppImage après la fermeture. Indisponible
  hors installeur / AppImage.
