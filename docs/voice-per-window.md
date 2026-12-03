# Une voix par fenêtre

État : idée retenue, pas commencée. Faisabilité Pocket TTS vérifiée le 2026-12-03 (voir plus bas).

## Besoin

Travail en multitâche sur plusieurs fils à lire (sujets différents, chacun dans sa fenêtre). En lisant l'un puis l'autre, on mélange les sujets. Une voix par fil permet de savoir à l'oreille quel fil est lu.

Ce n'est pas un dialogue entre personnages : la voix sert de repère de contexte.

## Comportement voulu

- Toujours la même touche, **F9**. Pas de touche par voix.
- Au moment de la lecture, l'app lit le **nom de la fenêtre au premier plan** et choisit la voix d'après lui.
- **Liste de voix choisie par l'utilisateur** : 3 ou 4 voix, dans un ordre fixé, réglables depuis le menu de l'icône et le fichier de config. L'app n'ajoute jamais de voix d'elle-même.
- Fenêtre inconnue : elle reçoit la voix suivante de la liste, en boucle (rang de la fenêtre modulo le nombre de voix). Avec 4 voix, la 5ᵉ fenêtre reprend la voix de la 1ʳᵉ. C'est accepté : il suffit d'ajouter des voix.
- Fenêtre connue : elle garde sa voix. L'association nom de fenêtre → voix est mémorisée.
- Le reste ne change pas : une nouvelle lecture coupe la précédente, F10 met en pause, Maj+F10 arrête.

Idées secondaires, optionnelles :

- dire le nom du fil avant le texte ;
- info-bulle ou notification qui affiche le fil lu ;
- MP3 rangés dans un dossier par fil ;
- forçage manuel d'une voix par raccourci, au cas où. F10, Maj+F9, Maj+F10 et F8 sont déjà pris.

Esquisse de config (noms à préciser) :

```toml
[window_voices]
enabled = true
voices = ["estelle", "charles", "voices/ma_voix.wav", "voices/voix_femme.mp3"]

# Rempli par l'app : nom de fenêtre -> rang dans `voices`.
[window_voices.assigned]
"Fil A - Windows Terminal" = 0
"Fil B - Windows Terminal" = 1
```

## Faisabilité Pocket TTS (vérifiée)

Aujourd'hui, la voix est fixée au démarrage du serveur (`--default-voice`, `app/src/tts/pocket.rs`), avec un serveur par langue. L'idée ne demande **pas** un serveur par voix : `POST /tts` accepte une voix par requête.

Testé avec pocket-tts 3.3.0 (release `v4.0.1`), modèle `french`, Windows 11, RTX 4090. Phrase courte, temps jusqu'au premier octet audio :

| Voix envoyée dans la requête | Résultat | 1ʳᵉ fois | Fois suivantes |
|---|---|---|---|
| Rien (voix par défaut du serveur) | OK | — | ~0 s |
| `voice_url=alba` (voix intégrée) | OK | ~1,1 s | ~0 s (reste en cache) |
| `voice_url=C:/…/voix.wav` (chemin local) | **400** : `voice_url must start with http://, https://, or hf://` | — | — |
| `voice_wav` (envoi du fichier WAV) | OK jusqu'à ~2 Mo, **400** `Request payload is too large` au-delà | ~0,7 s (10 s de voix) à ~3 s (20 s) | **même coût à chaque fois** |
| `voice_url=http://127.0.0.1:…/voix.wav` | OK | ~3,3 s | ~0 s, mais recalculé si on change de voix entre-temps |
| `voice_url=http://127.0.0.1:…/voix.safetensors` | OK | **~0,03 s** | ~0 s |

À noter :

- `voiceprep.rs` produit un WAV en 48 kHz, 25 s, soit 2,4 Mo : trop gros pour `voice_wav`.
- Un `.safetensors` contient l'état déjà calculé de la voix. Il est propre à un modèle : il en faut un par langue. Taille ~15 Mo, donc 4 voix × 2 langues ≈ 120 Mo.
- pocket-tts garde en cache les fichiers qu'il a téléchargés. En revanche, il ne garde qu'un petit nombre de voix clonées déjà calculées : passer d'une voix à l'autre en WAV recoûte ~3 s.

### Piste retenue

1. Pour chaque voix clonée de la liste et chaque langue, convertir une fois l'enregistrement préparé en `.safetensors` avec `pocket-tts export-voice --language <langue> <audio> <sortie>`. Le résultat est mis en cache à côté de `voice-cache/`.
2. Servir ces fichiers par un petit serveur HTTP interne à l'app, sur `127.0.0.1`, port libre, avec un chemin imprévisible si besoin.
3. Pour chaque requête `/tts`, envoyer `voice_url` : le nom pour une voix intégrée, l'URL locale du `.safetensors` pour une voix clonée.

Résultat : changer de voix coûte ~30 ms, avec toujours un seul serveur pocket-tts par langue.

Alternative plus simple mais lente : envoyer le WAV (rééchantillonné à 24 kHz pour rester sous ~2 Mo) à chaque requête, ce qui ajoute ~1 à 3 s à chaque lecture.

## Points ouverts

- **Titres qui changent** : le titre d'un terminal ou d'un onglet de navigateur suit souvent son contenu, donc un même fil peut changer de nom. Il faut une clé plus stable : programme plus motif du titre, ou règles modifiables par l'utilisateur.
- **Onglets** : les onglets d'une même fenêtre (Windows Terminal, navigateur) ont le même identifiant de fenêtre ; seul le titre les distingue.
- **Lire le titre de la fenêtre active** selon l'OS :
  - Windows : `GetForegroundWindow` + `GetWindowTextW`.
  - macOS : le titre des fenêtres d'une autre app demande l'autorisation d'enregistrement de l'écran ou d'accessibilité.
  - Linux : X11 via `_NET_ACTIVE_WINDOW` ; sous Wayland, pas de moyen générique.
- Il faut lire le titre **avant** la copie simulée de la sélection, au moment où F9 est relâché.
