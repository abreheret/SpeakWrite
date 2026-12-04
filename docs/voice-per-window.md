# Une voix par fenêtre

État : en cours. macOS : fait et testé (fenêtre au premier plan, voix par requête). Windows : écrit, compile, pas encore testé. Linux : à faire.

## Besoin

Travail en multitâche sur plusieurs fils à lire (sujets différents, chacun dans sa fenêtre). En lisant l'un puis l'autre, on mélange les sujets. Une voix par fil permet de savoir à l'oreille quel fil est lu.

Ce n'est pas un dialogue entre personnages : la voix sert de repère de contexte.

## Comportement

- Toujours la même touche, **F9** (et Maj+F9). Pas de touche par voix.
- Au moment de la lecture, l'app lit le **nom de la fenêtre au premier plan** et choisit la voix d'après lui.
- **Liste de voix choisie par l'utilisateur** : 3 ou 4 voix, dans un ordre fixé, réglables depuis le menu de l'icône (« Une voix par fenêtre ») et le fichier de config. L'app n'ajoute jamais de voix d'elle-même.
- Fenêtre inconnue : elle reçoit la voix la moins utilisée de la liste, la première en cas d'égalité. Les voix se suivent donc dans l'ordre, puis en boucle : avec 4 voix, la 5ᵉ fenêtre reprend la voix de la 1ʳᵉ. C'est accepté : il suffit d'ajouter des voix. Une voix ajoutée plus tard va à la fenêtre suivante.
- Fenêtre connue : elle garde sa voix. L'association fenêtre → rang de la voix est enregistrée dans la config.
- Retirer une voix de la liste : ses fenêtres reçoivent une autre voix à leur prochaine lecture, les autres gardent la leur.
- La lecture depuis le menu de l'icône et les exemples gardent la voix principale. Sous Windows, cliquer l'icône met la barre des tâches au premier plan.
- Le reste ne change pas : une nouvelle lecture coupe la précédente, F10 met en pause, Maj+F10 arrête.

Idées secondaires, optionnelles :

- dire le nom du fil avant le texte ;
- info-bulle ou notification qui affiche le fil lu ;
- MP3 rangés dans un dossier par fil ;
- forçage manuel d'une voix par raccourci, au cas où. F10, Maj+F9, Maj+F10 et F8 sont déjà pris.

Config (ajoutée à la fin des anciens fichiers, avec ses commentaires) :

```toml
[window_voices]
enabled = false
voices = ["estelle", "charles", "cosette", "marius"]

# Rempli par l'app : fenêtre -> rang de sa voix dans `voices`.
[window_voices.assigned]
"iTerm2 — Fil A" = 0
"iTerm2 — Fil B" = 1
```

## Clé d'une fenêtre

`Application — titre`, par exemple `iTerm2 — Intention du dernier commit`. Le titre est nettoyé de ce qui change tout seul pendant que la fenêtre reste le même fil (`window.rs`, testé) :

- symboles et emoji, dont l'indicateur d'activité d'un terminal (`⠂`, `✳`) ;
- taille d'un terminal (`80×24`) ;
- compteurs de messages non lus (`(109) YouTube`, `Réception (3)`) ;
- séparateurs laissés seuls par ces retraits.

Sans titre, la clé est le nom de l'application. `speakwrite --window` affiche la fenêtre au premier plan et sa clé toutes les 2 s, pour voir ce que l'app voit.

## Fenêtre au premier plan

- **macOS** : l'application au premier plan par `NSWorkspace.frontmostApplication`, puis le titre de sa fenêtre active par l'API d'Accessibilité (`AXUIElementCreateApplication` → `AXFocusedWindow` → `AXTitle`). SpeakWrite a déjà besoin de l'autorisation d'Accessibilité pour simuler Cmd+C ; lire les titres par la liste des fenêtres demanderait en plus l'enregistrement de l'écran. Délai de réponse limité à 0,3 s. Testé sur macOS 26 :
  - l'application active de l'élément système (`AXFocusedApplication` de `AXUIElementCreateSystemWide`) échoue avec `kAXErrorCannotComplete` (-25204), même avec l'autorisation, d'où le passage par `NSWorkspace` ;
  - `NSWorkspace` est tenu à jour par la boucle d'événements principale ; `--window` la fait tourner entre deux mesures.
- **Windows** : `GetForegroundWindow` + `GetWindowTextW`, nom de l'exécutable par `QueryFullProcessImageNameW`. Compile, pas encore testé.
- **Linux** : pas encore. X11 via `_NET_ACTIVE_WINDOW` ; sous Wayland, pas de moyen générique. Sans fenêtre connue, la voix principale lit.

Le titre est lu dans le thread de lecture, avant la copie simulée de la sélection.

## Faisabilité Pocket TTS (vérifiée)

La voix principale est fixée au démarrage du serveur (`--default-voice`), avec un serveur par langue. L'idée ne demande **pas** un serveur par voix : `POST /tts` accepte une voix par requête (`voice_url`, en formulaire `application/x-www-form-urlencoded` ; en `multipart/form-data` la voix est ignorée sans erreur).

Testé avec pocket-tts 3.3.0 (release `v4.0.1`), modèle `french`, Windows 11, RTX 4090. Phrase courte, temps jusqu'au premier octet audio :

| Voix envoyée dans la requête | Résultat | 1ʳᵉ fois | Fois suivantes |
|---|---|---|---|
| Rien (voix par défaut du serveur) | OK | — | ~0 s |
| `voice_url=alba` (voix intégrée) | OK | ~1,1 s | ~0 s (reste en cache) |
| `voice_url=C:/…/voix.wav` (chemin local) | **400** : `voice_url must start with http://, https://, or hf://` | — | — |
| `voice_wav` (envoi du fichier WAV) | OK jusqu'à ~2 Mo, **400** `Request payload is too large` au-delà | ~0,7 s (10 s de voix) à ~3 s (20 s) | **même coût à chaque fois** |
| `voice_url=http://127.0.0.1:…/voix.wav` | OK | ~3,3 s | ~0 s, mais recalculé si on change de voix entre-temps |
| `voice_url=http://127.0.0.1:…/voix.safetensors` | OK | **~0,03 s** | ~0 s |

Mêmes essais sur Mac à puce Apple, le 2026-12-04 : voix intégrée ~1,3 à 1,6 s la 1ʳᵉ fois par serveur, WAV ~1,1 s, `.safetensors` ~0,02 s ; `export-voice` prend 1,3 à 1,9 s par voix et par langue.

À noter :

- `voiceprep.rs` produit un WAV en 48 kHz, 25 s, soit 2,4 Mo : trop gros pour `voice_wav`.
- Un `.safetensors` contient l'état déjà calculé de la voix. Il est propre à un modèle : il en faut un par langue. Taille ~15 Mo, donc 4 voix × 2 langues ≈ 120 Mo.
- pocket-tts ne garde en mémoire qu'un petit nombre de voix clonées déjà calculées : passer d'une voix à l'autre en WAV recoûte ~3 s.
- pocket-tts garde ce qu'il télécharge dans `~/.cache/pocket_tts/<sha256 de l'URL>.<extension>`, et ne retélécharge **jamais** une URL déjà en cache, même après redémarrage. Vérifié sur Mac : le fichier est repris sans contacter le serveur, et un fichier déposé là sous une URL dont l'hôte n'existe pas est lu sans erreur.

### Piste retenue (faite)

1. Pour chaque voix clonée et chaque langue, l'enregistrement préparé est converti une fois en `.safetensors` avec `pocket-tts export-voice --language <langue> <audio> <sortie>`, rangé dans `voice-cache/` (`<empreinte>-<langue>-<version pocket-tts>.safetensors`).
2. Ce fichier est déposé (lien physique, sinon copie) dans le cache de pocket-tts sous une URL fixe, `http://speakwrite.invalid/voices/<empreinte>.safetensors`. L'empreinte change avec le fichier.
3. Chaque requête `/tts` envoie `voice_url` : le nom pour une voix intégrée, cette URL pour une voix clonée ; rien quand la voix de la fenêtre est la voix principale.

Résultat : changer de voix coûte ~30 ms, avec toujours un seul serveur pocket-tts par langue, et sans serveur HTTP. Mesuré sur Mac : premier son en 52 ms avec une voix clonée prise dans le cache.

Le serveur HTTP local prévu au départ servait les mêmes fichiers, mais sur un port libre, donc différent à chaque démarrage : nouvelle URL, et 15 Mo de plus dans le cache de pocket-tts par voix, langue et démarrage.

Les exports se font en arrière-plan au démarrage et à chaque changement de la liste, pour les langues de lecture en cours ; sinon à la première lecture. Si une voix ne peut pas servir (fichier absent, export en échec, autre version de pocket-tts qui ne trouverait pas le cache), l'erreur va au journal et la voix principale lit.

## Points ouverts

- **Titres qui changent vraiment** : le titre d'une session suit souvent son sujet ; quand le sujet change, la fenêtre devient une nouvelle fenêtre et reçoit une autre voix. Piste : règles modifiables par l'utilisateur (motif du titre → voix).
- **Onglets** : les onglets d'une même fenêtre (Windows Terminal, navigateur) ont le même identifiant de fenêtre ; seul le titre les distingue, ce qui suffit tant que les titres diffèrent.
- **Fenêtres anciennes** : `[window_voices.assigned]` grandit avec chaque nouvelle fenêtre. « Oublier les fenêtres connues » vide la liste ; pas de nettoyage automatique.
- **Voix intégrées** : ~1,3 s à leur première lecture après chaque démarrage d'un serveur ; elles ne sont pas préparées à l'avance.
- **Windows** à tester, **Linux** à écrire.
