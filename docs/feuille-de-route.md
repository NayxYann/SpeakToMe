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

## Ensuite

- [ ] Retours sur du vrai matériel (Windows et Linux, micros stéréo, pare-feu).
- [ ] Test du micro hors conversation (vumètre dans les paramètres).
- [ ] Opus en option (moins de débit, utile en Wi-Fi chargé ou par VPN).
- [ ] Annulation d'écho acoustique (haut-parleurs sans casque).
- [ ] Raccourci global « appuyer pour parler » / couper le micro.
- [ ] Paquet `.deb` en plus de l'AppImage.
