# Pièges de l'audio

Ce qui a déjà coûté du temps (DuoVoice, DualVoice, SpeakToMe). À relire avant
de modifier `dsp.rs`, `jitter.rs` ou `engine.rs`.

## 1. L'écho stéréo (DuoVoice)

**Symptôme** : voix doublée, métallique, « dans un tuyau », parfois presque
inaudible, surtout avec un micro de portable, de webcam ou certains casques.

**Cause** : DuoVoice ramenait le micro en mono par la **moyenne des canaux**.
Beaucoup de micros « stéréo » ont deux capsules espacées de quelques
centimètres (décalage de quelques dixièmes de milliseconde entre les canaux),
ou un canal inversé, ou un canal décalé par le pilote. Moyenner deux copies
décalées crée un **filtre en peigne** ; deux copies inversées s'annulent.
RNNoise, qui ne traite que du mono, prend ce son abîmé pour de la voix.

**Règle** : on ne mélange jamais les canaux du micro. `ChannelPicker` garde le
canal le plus fort (énergie lissée sur 150 ms, changement seulement à +6 dB et
au plus toutes les 0,5 s). Aucun réglage n'est proposé : c'est voulu. À la
sortie, la voix reçue (mono) est copiée à l'identique sur tous les canaux.
Tests : `micro_stereo_decale_sans_peigne`, `canaux_en_opposition_ne_s_annulent_pas`.

## 2. Le retard de RNNoise

RNNoise (`nnnoiseless`) rend sa sortie avec **480 échantillons (10 ms)** de
retard (mesuré). Pour une intensité < 100 %, le son d'origine est mélangé au
son débruité : il doit être retardé d'exactement autant, sinon on entend la
voix deux fois à 10 ms d'écart. Test : `denoise_sans_voix_en_double` (sur le
vrai RNNoise, avec un signal non périodique).

RNNoise traite un son continu pur (sinusoïde) comme du bruit : pour tester la
chaîne avec une tonalité, couper le débruitage.

## 3. Les tampons de PulseAudio / PipeWire (cpal)

- **Sortie** : avec le tampon par défaut, PulseAudio remplit d'abord **2 s** de
  son (2 s de retard). On demande toujours `BufferSize::Fixed` ≈ 20 ms
  (`OUTPUT_MS`). À 10 ms, un PC occupé un instant vidait la carte son (petit
  claquement) ; 20 ms coûtent ~9 ms de latence mesurée et doublent la marge.
- **Micro** : avec 10 ms, certaines sources (virtuelles, testées avec
  `module-sine-source`) ne livrent presque rien. Le moteur ouvre d'abord le
  micro avec 10 ms ; si, après 1,5 s, il livre moins de la moitié de son débit,
  le fil réseau le rouvre avec le tampon du pilote (`capture_starved`).
- Avec le tampon du pilote, le micro arrive par **gros blocs** (jusqu'à
  ~350 ms). Le fil d'envoi ne prend pas un gros bloc pour du retard (seuil de
  rattrapage = deux blocs) et envoie à **cadence fixe** (une trame / 10 ms) :
  sinon l'autre reçoit des rafales et son tampon de lecture coupe.

## 3 bis. Un compteur pour la voix seule (petites coupures de la 0.1 / 0.2)

Le chiffrement numérote **tous** les messages d'une connexion (nonce) : voix,
mais aussi latence (ping/pong), micro coupé, déconnexion. Le tampon de lecture
range la voix par ce numéro. Si un numéro sert à autre chose, le tampon attend
une trame qui n'arrivera jamais et la masque (copie atténuée) : une petite
coupure à chaque mesure de latence. DuoVoice n'avait pas ce problème : ses
paquets de voix avaient leur propre compteur, la latence passait à part.

**Règle** : tout message chiffré reçu qui n'est pas de la voix est annoncé au
tampon (`Packet::skip`), qui saute son numéro sans trou. Test :
`numeros_hors_voix_sautes_sans_trou`. Vérifier sur une vraie conversation :
dans le journal, « masqués » ne doit pas augmenter entre deux relevés.

Mesures sur deux ordinateurs (réseaux isolés, micro virtuel cadencé) :
0.2 → 22 trames masquées toutes les 30 s ; 0.3 → 0.

## 3 ter. Ne jamais jeter de voix dans le tampon de lecture

- Réduire la réserve (après 10 s stables) : la trame en trop n'est retirée que
  si elle est silencieuse.
- Retard accumulé : on ne rattrape que si l'excès dure plus d'une seconde ; une
  sortie audio qui marque une pause puis rattrape n'est pas du retard.
- Envoi : cadence calculée sur le temps écoulé (`pacing`), pas une trame par
  réveil (Windows réveille par paliers de ~15,6 ms).

## 4. Les sources « moniteur » (Linux)

PulseAudio et PipeWire proposent comme « micro » des sources `*.monitor` qui
captent ce qui sort des haut-parleurs. Les choisir renvoie à l'autre sa propre
voix : un écho garanti. Elles sont retirées de la liste.

## 5. L'AppImage et l'audio

- Hôte cpal **PulseAudio** (client écrit en Rust, aucune bibliothèque à
  embarquer) : marche avec PipeWire (`pipewire-pulse`) et PulseAudio. ALSA en
  secours (`libasound` est celle du système : linuxdeploy ne l'embarque pas,
  sinon les greffons ALSA du système ne sont plus trouvés).

## 6. Pile des fils

Le tampon de lecture (64 trames) pèse ~64 Ko : il est sur le tas (`Box`),
sinon les copies successives débordent la pile du fil réseau en debug.

## 7. Écho acoustique

Si l'autre s'entend lui-même, c'est que ta sortie (haut-parleurs) repasse dans
ton micro. RNNoise ne l'enlève pas (ce n'est pas du bruit). Solution actuelle :
un casque. Une annulation d'écho acoustique est dans la feuille de route.
