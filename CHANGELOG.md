# Journal des versions

Toutes les évolutions notables de SpeakToMe sont décrites ici.
Format inspiré de [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/),
numérotation [SemVer](https://semver.org/lang/fr/). Les notes de chaque Release
GitHub sont tirées de ce fichier.

## [Non publié]

## [1.1.1] — 2026-12-22 · À ta façon

### Ajouté

- **Désinstaller** depuis Paramètres › à propos, comme LaunchMe : « désinstaller,
  garder mes réglages » ou « tout supprimer » (réglages, favoris, apparences,
  journal), avec confirmation. Le démarrage avec le système est retiré dans les
  deux cas.
- **Clic droit sur un ordinateur** : se connecter (ou rejoindre), personnaliser,
  favori, oublier, comme le menu des jeux de LaunchMe.
- **Personnaliser un ordinateur**, tout en un : nom affiché, icône (écran,
  portable, tour, console…) et couleur.
- « + ajouter un ordinateur » ouvre la même fenêtre (adresse IP, nom, icône,
  couleur) à la place du champ en bas de la barre.

### Modifié

- Barre de gauche au format de LaunchMe : chaque ordinateur a son icône (avec
  une pastille : verte en conversation, violette s'il veut te parler) ;
  réduite, il ne reste que les icônes, en carrés, séparées par un trait.
- Logo (barre et « à propos ») : le dessin seul, sans son fond carré.

## [1.1.0] — 2026-12-22 · Barre réduite

### Ajouté

- **Barre de gauche réduite** (bouton « / », comme LaunchMe) : elle se
  replie et se déplie en douceur (300 ms), d'une seule animation. Les points
  des ordinateurs ne bougent pas, les textes s'effacent, le bouton « + » reste
  (un clic déplie la barre pour saisir une adresse). L'état est retenu, sans
  animation au démarrage.
- Le logo SpeakToMe et le bouton violet « SPEAKTOME » en bas ouvrent la page
  GitHub.

## [1.0.2] — 2026-12-22 · Touche F5

### Modifié

- Le bouton ⟳ affiche sa touche **F5**, comme LaunchMe (Maj + clic : relance).
- Liens vers l'ancien dépôt DuoVoice retirés de la documentation.

## [1.0.1] — 2026-12-22 · Au centre

### Corrigé

- **Fenêtre au centre de l'écran** à l'ouverture, et aussi à la première
  ouverture depuis la zone de notification (démarrage automatique) : elle ne
  s'affiche plus en décalé. Ensuite, elle revient là où tu l'avais laissée
  (comme LaunchMe).

## [1.0.0] — 2026-12-22 · Première version officielle

### Corrigé

- **Saccades d'une dizaine de secondes** quand la fenêtre est cachée ou en
  arrière-plan (Windows 11) : Windows bridait SpeakToMe (« mode efficacité »)
  et ignorait sa minuterie fine. Le bridage est maintenant refusé, et la
  minuterie de Windows passe à 1 ms pendant une conversation.
- Les raccourcis clavier fonctionnent dès l'ouverture de la fenêtre, sans
  clic préalable.

### Ajouté

- **F5** : chercher une mise à jour (comme ⟳).
- **Maj + F5** ou **Maj + clic sur ⟳** : relancer complètement SpeakToMe.

## [0.3.4-alpha.1] — 2026-12-17 · Équilibré

### Modifié

- **Débruitage « équilibré » (65 %) par défaut**, au lieu de 80 % (aucun
  préréglage n'était coché). Si tu avais gardé la valeur d'origine, elle passe
  à « équilibré » ; un préréglage choisi est conservé.

## [0.3.3-alpha.1] — 2026-12-17 · Plus de marge

### Corrigé

- **Petits claquements** quand le PC est occupé un instant : la carte son
  reçoit maintenant des blocs de 20 ms au lieu de 10 ms (marge doublée, environ
  10 ms de latence en plus, inaudible dans une conversation).
- **Saturation à 200 %** : une voix forte n'est plus coupée net, elle est
  arrondie en douceur (limiteur).

### Modifié

- Sous Windows, la réception du son est en priorité élevée, comme l'envoi.

## [0.3.2-alpha.1] — 2026-12-17 · Icône du bureau

### Corrigé

- **Icône du bureau** : si tu l'avais demandée à l'installation puis
  supprimée, elle revenait à chaque mise à jour. Une mise à jour ne la recrée
  plus ; elle garde celle qui est encore là. Vérifié par la CI sous Windows.

### Modifié

- Publication plus rapide : la compilation de la release réutilise le cache,
  et le script de l'installeur est vérifié dans un job à part (comme LaunchMe).

## [0.3.1-alpha.1] — 2026-12-17 · Tout pareil

### Corrigé

- **Nom sur le réseau** : le champ était vide au premier lancement, alors que
  SpeakToMe s'annonçait déjà avec le nom de l'ordinateur. Il est maintenant
  rempli avec ce nom (modifiable) ; vidé, il affiche en gris le nom utilisé.
- La taille de fenêtre retenue respecte le nouveau minimum (820 × 600).

### Modifié

- **Même action, même bouton**, comme LaunchMe 1.0.2 :
  - « couper le micro / rétablir le micro », « se déconnecter » et l'étoile
    des favoris sont les mêmes boutons, au même endroit, en attente comme en
    conversation (« se déconnecter » n'est plus rouge dans un cas et gris dans
    l'autre ; l'étoile remplace « ajouter / retirer des favoris ») ;
  - les mots du micro sont ceux de la zone de notification ;
  - le bouton micro de la barre du haut est retiré (il est dans « connexion »).
- **Même élément, même visuel**, repris de LaunchMe 1.0.2 : un seul champ de
  saisie (nom, adresse IP, code couleur), une seule pastille de couleur, une
  seule entrée de menu (menu ☰ et listes des micros et sorties, « quitter » en
  rouge), le même fond assombri derrière les paramètres, un vrai bouton « ok »
  dans le sélecteur de couleur.
- Un seul ⟳ (mises à jour) : la liste des micros et des sorties se relit
  toute seule à l'ouverture de la liste.
- « MICRO » et « SORTIE » ont le même titre que les sections des paramètres.
- Le raccourci « Entrée » n'est plus affiché sous un seul des états (tous les
  raccourcis sont dans Paramètres › Raccourcis).

## [0.3.0-alpha.1] — 2026-12-16 · Favoris en priorité

### Ajouté

- Bouton **⟳** en haut de la fenêtre : cherche une mise à jour tout de suite
  (le résultat s'affiche dans la barre d'état, le bandeau réapparaît s'il y en
  a une). Il tourne pendant la recherche, et s'allume quand une version est
  disponible.
- **Connexion automatique aux favoris** : un favori qui se connecte à toi est
  rejoint aussitôt, même si SpeakToMe attendait un autre favori.
- **Favoris pendant une connexion** : « ajouter aux favoris » en attente,
  étoile à côté de « se déconnecter » en conversation.

### Corrigé

- **Petites coupures pendant qu'on parle** (0.1 et 0.2). Les mesures de
  latence prenaient des numéros dans la suite des trames de voix : toutes les
  ~2,5 s, le tampon de lecture attendait deux trames qui n'existaient pas et
  les remplaçait par une copie atténuée. Ces numéros sont maintenant sautés
  sans trou, comme dans DuoVoice où la voix avait son propre compteur.
- Le fil réseau ne traitait ses minuteries (latence, délais) qu'une fois tous
  les 256 paquets pendant une conversation ; c'est maintenant toutes les 10 ms.
- Le tampon de lecture ne jette plus de voix : la réduction de la réserve
  attend un silence, et le rattrapage du retard n'agit que sur un retard qui
  dure plus d'une seconde (une sortie audio qui hoquette n'en est pas un).
- Envoi à la cadence du temps réel calculée sur le temps écoulé : sous Windows,
  l'horloge réveille par paliers de ~15,6 ms et l'envoi prenait du retard.

## [0.2.0-alpha.1] — 2026-12-16 · Clair, sombre et sur mesure

### Ajouté

- **Thème clair**, réglage Paramètres › Apparence › Thème : système, clair ou
  sombre. « système » suit le réglage de Windows ou du bureau Linux (comme
  LaunchMe 1.0).
- **Couleur d'accent libre** : pastille arc-en-ciel, sélecteur de teinte et de
  luminosité, code hexadécimal.
- **Préréglages du débruitage** sous le curseur : faible (30 %), équilibré
  (65 %), fort (90 %).
- **« jusqu'à 200 % »** directement dans le panneau « sortie ».
- **Menu ☰** en haut à droite, comme LaunchMe : paramètres, journal de
  diagnostic, à propos, quitter.

### Modifié

- Fenêtre un peu plus grande à l'ouverture (900 × 640, minimum 820 × 600) et
  panneau « son » réorganisé : plus rien ne se chevauche.
- « actualiser » (liste des micros et sorties) est rangé à côté du titre
  « sortie ».
- Plus de halo derrière le panneau « conversation ».
- Panneau « connexion » sans grand vide : contenu centré, avec une vignette
  d'état à gauche (comme la jaquette de LaunchMe).
- Toutes les couleurs passent par le thème (mêmes teintes que LaunchMe).

### Corrigé

- La version 0.1.0-alpha.1 plantait au démarrage (vérification des mises à
  jour) ; elle a été republiée corrigée. Tout plantage est désormais écrit dans
  le journal, et la CI lance réellement l'application sous Windows et Linux.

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
