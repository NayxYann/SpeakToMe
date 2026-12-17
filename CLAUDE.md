# SpeakToMe — notes pour reprendre le travail

Intercom vocal entre deux ordinateurs du réseau local, Windows et Linux, en
Rust + Slint. Successeur de DuoVoice (https://github.com/NayxYann/DuoVoice) ;
dépôt, sécurité, interface et code organisés comme LaunchMe
(https://github.com/NayxYann/LaunchMe).
Le propriétaire (NayxYann) écrit en français : réponses, textes de l'interface,
messages de commit et documentation **en français**.

## À lire d'abord

- `docs/cahier-des-charges.md` : **la référence**. Toute décision nouvelle y est
  reportée avant ou avec le code qui l'implémente.
- `docs/feuille-de-route.md` : ce qui est fait, ce qui vient ensuite.
- `docs/pieges-audio.md` : **à relire avant de toucher à l'audio** (écho
  stéréo, retard de RNNoise, tampons de PulseAudio, sources « moniteur »).

## Organisation

- `crates/speaktome-core` : logique sans interface ni périphérique (protocole,
  chiffrement, tampon de lecture, traitement du son, découverte, réglages,
  mises à jour). Tout ce qui peut être testé l'est ici.
- `crates/speaktome` : application Slint (`ui/*.slint`), moteur audio (cpal),
  réseau, zone de notification ; traductions dans
  `lang/en/LC_MESSAGES/speaktome.po` (le texte source des `@tr()` est en français).
- `assets/` : police JetBrains Mono (OFL), icônes Lucide, icône de l'application.
- `packaging/` : installeur Inno Setup (Windows), fichiers AppImage (Linux).
- `.github/workflows/` : `ci.yml` (fmt, clippy, tests Linux + Windows, audit),
  `release.yml` (installeur, AppImage, SHA256SUMS, attestations, Release).

## Règles de travail

- Une branche + une PR par chantier ; fusion quand la CI est verte. Pas de push
  direct sur `main`.
- Avant de pousser : `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test --all`.
- Chaque PR visible pour l'utilisateur complète la section « Non publié » de
  `CHANGELOG.md` (Ajouté / Modifié / Corrigé), en français simple.
- Release : dans une PR « Version X.Y.Z », renommer « Non publié » en
  `## [X.Y.Z] — AAAA-MM-JJ · Nom` (et recréer une section « Non publié » vide),
  mettre la version dans `Cargo.toml` (workspace) et `docs/feuille-de-route.md`.
  **La fusion dans `main` publie** : `release.yml` voit une version sans Release,
  construit, crée l'étiquette `vX.Y.Z` et la Release. Les versions
  `-alpha.N` / `-beta.N` sont publiées en « pre-release ».
- Textes de l'interface : `@tr("texte en français")` dans les `.slint`, puis
  la traduction dans `speaktome.po` (test `tests/traductions.rs`). Côté Rust :
  `tr()` de `i18n.rs` (test dans le même fichier).
- **Un élément = un visuel** (comme LaunchMe 1.0.2) : réutiliser les briques
  de `ui/widgets.slint` (`Btn`, `IconButton`, `Toggle`, `TextField`, `Swatch`,
  `MenuEntry`, `Theme.scrim`) et, pour une action, son composant de `app.slint`
  (`MuteButton`, `DisconnectButton`, `FavoriteButton`). Jamais de bouton fait
  main ni de couleur codée en dur. Une même icône = une même action.
- Icônes : Lucide (`assets/icons/ui`, traits blancs), déclarées dans `ui/icons.slint`.
- Vérifier l'interface : `cargo run -p speaktome -- --demo` (ou `--demo=talking`,
  `--demo=waiting`, `--demo=settings`) : ordinateurs fictifs, pas de réseau.
- Les noms des assets de release sont lus par le système de mise à jour
  (`speaktome-core/src/update.rs`) : `SpeakToMe-<version>-windows-setup.exe`,
  `SpeakToMe-<version>-x86_64.AppImage`, `SHA256SUMS.txt`. Ne pas les changer
  sans changer le code.
- Audio : rien d'autre que des échanges avec des files sans verrou dans les
  fonctions de rappel des périphériques (pas d'allocation, pas de journal).
- Protocole : tout paquet reçu est non fiable ; une version incompatible change
  l'en-tête (`STM1` → `STM2`).
- L'audio réel, la zone de notification et les installeurs ne se valident que
  sur de vraies machines Windows et Linux (le propriétaire teste).
