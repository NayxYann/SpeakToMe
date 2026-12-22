# Feuille de route

## Fait

- Cahier des charges. Reprise de DuoVoice 1.4.8 (fonctions) et de LaunchMe
  (dépôt, sécurité, interface, mises à jour).

## Publié — v0.1.0-alpha.1 « fondations »

- [x] Workspace Rust : `speaktome-core` + `speaktome`.
- [x] Protocole `STM1` : annonces, connexion des deux côtés (comme DuoVoice),
      voix et contrôle chiffrés.
- [x] Chiffrement X25519 + ChaCha20-Poly1305, code de vérification, anti-rejeu.
- [x] Tampon de lecture (pertes, désordre, rattrapage), repris de DuoVoice 1.4.7.
- [x] Correction de l'écho stéréo, RNNoise aligné, rééchantillonnage.
- [x] Moteur audio cpal (WASAPI ; PulseAudio/PipeWire puis ALSA), tampons de
      10 ms, repli automatique du micro.
- [x] Découverte sur chaque carte réseau, adresse IP à la main, favoris,
      connexion automatique au démarrage.
- [x] Fenêtre Slint (petite), paramètres, raccourcis, français / anglais.
- [x] Zone de notification, démarrage avec le système, instance unique, journal.
- [x] Mises à jour (Releases GitHub, SHA-256, installation en un clic).
- [x] CI Linux + Windows, audit des dépendances ; release : installeur Windows,
      AppImage, SHA256SUMS, attestations de provenance.

## Publié — v0.2.0-alpha.1 « clair, sombre et sur mesure »

- [x] Thème système / clair / sombre, couleur d'accent libre (comme LaunchMe 1.0).
- [x] Panneau « son » sans chevauchement, préréglages du débruitage, 200 % visible.
- [x] Menu ☰ comme LaunchMe ; plantage au démarrage journalisé ; test de démarrage en CI.

## Publié — v0.3.0-alpha.1 « favoris en priorité »

- [x] Bouton ⟳ pour chercher une mise à jour depuis la fenêtre principale.
- [x] Favoris ajoutés ou retirés pendant une connexion.
- [x] Connexion automatique : un favori connecté à nous est rejoint en priorité.

## Publié — v0.3.1-alpha.1 « tout pareil »

- [x] Petites coupures pendant qu'on parle corrigées (0.3.0).
- [x] Même action, même bouton ; même élément, même visuel (comme LaunchMe 1.0.2).
- [x] Nom sur le réseau rempli avec le nom de l'ordinateur au premier lancement.

## Publié — v0.3.2-alpha.1 « icône du bureau »

- [x] Une mise à jour ne recrée plus une icône du bureau supprimée.
- [x] Release plus rapide (cache, installeur vérifié à part).

## Publié — v0.3.3-alpha.1 « plus de marge »

- [x] Sortie avec des blocs de 20 ms (plus de claquements quand le PC est occupé).
- [x] Limiteur doux à la place de la coupure nette (200 %).
- [x] Réception en priorité élevée sous Windows.

## Publié — v0.3.4-alpha.1 « équilibré »

- [x] Débruitage « équilibré » (65 %) par défaut.

## Publié — v1.0.0 « première version officielle »

- [x] Plus de saccades quand la fenêtre est cachée (bridage de Windows 11 refusé).
- [x] F5 : mise à jour ; Maj + F5 ou Maj + clic sur ⟳ : relance complète.
- [x] Raccourcis clavier actifs dès l'ouverture.

## Publié — v1.0.1 « au centre »

- [x] Fenêtre centrée à l'ouverture et depuis la zone de notification.

## Publié — v1.0.2 « touche F5 »

- [x] Touche F5 affichée sur le bouton ⟳ (comme LaunchMe).

## Publié — v1.1.0 « barre réduite »

- [x] Barre de gauche réductible, animation fluide (comme LaunchMe).
- [x] Logo et bouton « SPEAKTOME » : liens vers GitHub.

## Publié — v1.1.1 « à ta façon »

- [x] Barre de gauche au format de LaunchMe (icônes, carrés en barre réduite).
- [x] Clic droit sur un ordinateur ; nom, icône et couleur personnalisables.
- [x] Désinstaller (garder les réglages ou tout supprimer), comme LaunchMe 1.1.7.
- [x] Logo sans fond carré.

## Ensuite

- [ ] Retours sur du vrai matériel (Windows et Linux, micros stéréo, pare-feu).
- [ ] Test du micro hors conversation (vumètre dans les paramètres).
- [ ] Opus en option (moins de débit, utile en Wi-Fi chargé ou par VPN).
- [ ] Annulation d'écho acoustique (haut-parleurs sans casque).
- [ ] Raccourci global « appuyer pour parler » / couper le micro.
- [ ] Paquet `.deb` en plus de l'AppImage.
