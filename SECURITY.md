# Sécurité

## Signaler une faille

Merci de **ne pas** ouvrir d'issue publique. Utilise le signalement privé de GitHub :
onglet **Security** › **Report a vulnerability** du dépôt
(https://github.com/NayxYann/SpeakToMe/security/advisories/new).

Indique la version de SpeakToMe, le système, et comment reproduire. Réponse
visée sous 7 jours.

## Versions suivies

Seule la dernière version publiée reçoit des correctifs.

## Ce que fait SpeakToMe pour ta sécurité

- **Personne ne t'écoute sans ton choix** : ton micro n'est envoyé que lorsque
  *tu* t'es connecté à un ordinateur **et** que cet ordinateur s'est connecté à
  toi. Être « vu » sur le réseau ne suffit pas.
- **Voix chiffrée de bout en bout** : clés X25519 éphémères, nouvelles à chaque
  connexion et jamais écrites sur le disque ; clés dérivées par HKDF-SHA256,
  une par sens ; chaque paquet est chiffré et authentifié (ChaCha20-Poly1305,
  en-tête compris). Un paquet modifié, rejoué ou venant d'un autre ordinateur
  est ignoré. La déconnexion et les mesures de latence sont chiffrées aussi :
  un tiers ne peut ni écouter, ni injecter de son, ni couper la conversation.
- **Code de vérification** : les deux écrans affichent le même code à 6 chiffres.
  S'il diffère, quelqu'un s'est interposé sur le réseau. (Sans comparaison du
  code, l'échange de clés ne protège pas contre une interposition active : un
  attaquant capable de modifier le trafic du réseau local pourrait se placer au
  milieu. Il resterait visible au code.)
- **Paquets du réseau jamais crus** : tailles, textes et types vérifiés ; un
  paquet invalide est ignoré. Les noms affichés sont nettoyés (pas de
  caractères de contrôle, 48 octets au plus).
- **Mises à jour** : téléchargées uniquement depuis les Releases de ce dépôt, en
  HTTPS ; la somme SHA-256 de chaque fichier est vérifiée avant installation ;
  rien n'est installé sans ton accord. Chaque fichier publié porte une
  attestation de provenance GitHub : `gh attestation verify <fichier> --repo NayxYann/SpeakToMe`.
- **Aucun compte, aucun serveur** : seule la recherche de mises à jour contacte
  Internet (GitHub), et elle se désactive dans les paramètres.
- **Journal** : événements et compteurs seulement, jamais de son.
- Dépendances surveillées par Dependabot et `cargo deny` (failles connues,
  licences, provenance) à chaque modification.
