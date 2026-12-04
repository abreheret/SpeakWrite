//! User configuration (TOML) and per-OS locations.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

/// The `[window_voices]` section, also appended to files written before it existed.
macro_rules! window_voices_section {
    () => {
        r#"
[window_voices]
# Une voix par fenêtre : la touche de lecture choisit la voix d'après la fenêtre au premier
# plan, pour reconnaître à l'oreille quel fil est lu. Se règle aussi dans le menu de l'icône.
# La lecture depuis le menu et les exemples gardent la voix de [pocket].
enabled = false
# Les voix, dans l'ordre : chaque nouvelle fenêtre prend la voix la moins utilisée, la
# première en cas d'égalité. Au-delà de la dernière, les voix reprennent en boucle.
# Même syntaxe que la voix de [pocket] : voix fournie ou enregistrement à cloner.
voices = ["estelle", "charles", "cosette", "marius"]

# Rempli par l'app : fenêtre -> rang de sa voix dans `voices` (0 pour la première).
# Se corrige à la main ; vider la section réattribue les voix.
[window_voices.assigned]
"#
    };
}

/// Written on first launch; also the source of the defaults.
const DEFAULT_CONFIG: &str = concat!(
    r#"# Configuration de SpeakWrite.
# Après modification : menu de l'icône > « Recharger la configuration ».

[interface]
# Langue du menu et des fenêtres : "french" ou "english". Se change aussi dans le menu.
language = "french"

[hotkeys]
# Syntaxe : "F9", "Ctrl+Shift+L", "Alt+F2"...
read = "F9"         # lire la sélection
pause = "F10"       # mettre en pause / reprendre la lecture
stop = "Shift+F10"  # arrêter la lecture
save = "Shift+F9"   # lire la sélection et l'enregistrer en MP3

[selection]
# Remettre le presse-papier tel qu'il était après avoir copié la sélection.
restore_clipboard = true
# Si rien n'est sélectionné, lire le contenu actuel du presse-papier.
fallback_to_clipboard = true
# Délai maximal d'attente de la copie, en millisecondes.
copy_timeout_ms = 500
# Linux : lire directement la sélection primaire (texte surligné), sans simuler de copie.
linux_primary_selection = true

[playback]
# Vitesse de lecture : 1.0 = normale, 1.25 = 25 % plus rapide, 0.8 = plus lente.
# La hauteur de la voix ne change pas. Entre 0.5 et 2.0.
speed = 1.0

[recording]
# Enregistrer aussi chaque lecture en MP3, telle qu'entendue (voix et vitesse).
# Maj+F9 lit et enregistre une fois, même quand cette option est désactivée.
enabled = false
# Dossier des enregistrements. Vide : Musique/SpeakWrite.
folder = ""
# Débit MP3 en kbit/s, de 32 à 160 : 64 suffit pour la voix.
bitrate_kbps = 64

[dictation]
enabled = true
# Maintenir cette touche pour dicter : le texte s'écrit dans le champ actif.
# Une touche sans modificateur (F8, Pause...) : avec Ctrl ou Alt enfoncé, la frappe simulée
# déclencherait des raccourcis.
hotkey = "F8"
# "type" : écrit au fil de la parole. "paste" : colle tout au relâchement (plus rapide,
# et compatible avec les applications qui ignorent la frappe simulée).
insert = "type"
# Ajoute une espace après chaque dictée, pour enchaîner les phrases.
trailing_space = true
# La capture continue un peu après le relâchement, pour ne pas couper la dernière syllabe.
release_delay_ms = 300
# Calcul : "auto" (carte graphique si disponible), "cuda", "metal" ou "cpu".
device = "auto"
# Modèle Kyutai sur Hugging Face (téléchargé une fois, environ 2,4 Go).
model = "kyutai/stt-1b-en_fr-candle"

[tts]
# Moteur de voix. Disponible : "pocket" (Kyutai Pocket TTS, local, sur le processeur).
engine = "pocket"

[pocket]
# Langue de lecture : "auto" reconnaît la langue du texte, ligne par ligne, parmi
# auto_languages. Ou une langue fixe : "french", "english", "german", "spanish",
# "italian", "portuguese", "dutch".
language = "auto"
# Langues reconnues en mode "auto" ; la première sert quand le texte est trop court pour
# trancher. Chaque langue fait tourner son propre modèle (0,5 à 0,8 Go de mémoire).
auto_languages = ["french", "english"]
# Voix : se choisit dans le menu de l'icône (Voix > ...), qui met à jour cette ligne.
# - une voix fournie : "estelle", "cosette", "marius"...
# - un enregistrement à cloner (.wav, .mp3, .m4a...) : "voices/ma_voix.wav", chemin relatif
#   au dossier de ce fichier ou absolu. Le clonage demande d'accepter les conditions sur
#   https://huggingface.co/kyutai/pocket-tts puis `uvx --from huggingface_hub hf auth login`.
# La même voix lit toutes les langues. Vide : la voix fournie de chaque langue
# (« estelle » en français, « alba » en anglais).
voice = ""
# Exécutable pocket-tts. Vide : téléchargé automatiquement (version figée, empreinte vérifiée).
binary = ""

[pronunciation]
# Remplacements mot à mot avant la synthèse des textes en français (sensibles à la casse).
# Kyutai = "kiou-taï"
# OTAN = "otane"
"#,
    window_voices_section!()
);

#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    pub interface: InterfaceConfig,
    pub hotkeys: HotkeysConfig,
    pub selection: SelectionConfig,
    pub playback: PlaybackConfig,
    pub recording: RecordingConfig,
    pub dictation: DictationConfig,
    pub tts: TtsConfig,
    pub pocket: PocketConfig,
    #[serde(default)]
    pub pronunciation: BTreeMap<String, String>,
    pub window_voices: WindowVoicesConfig,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InterfaceConfig {
    pub language: UiLanguage,
}

/// Language of the menu and dialogs (the reading language is `PocketConfig::language`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiLanguage {
    French,
    English,
}

impl UiLanguage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::French => "french",
            Self::English => "english",
        }
    }

    /// The other one: the menu switches between the two.
    pub fn other(self) -> Self {
        match self {
            Self::French => Self::English,
            Self::English => Self::French,
        }
    }

    /// The text for this language.
    pub fn pick<'a>(self, french: &'a str, english: &'a str) -> &'a str {
        match self {
            Self::French => french,
            Self::English => english,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct HotkeysConfig {
    pub read: String,
    pub pause: String,
    pub stop: String,
    pub save: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RecordingConfig {
    pub enabled: bool,
    pub folder: String,
    pub bitrate_kbps: u32,
}

impl RecordingConfig {
    /// The configured folder, or `Music/SpeakWrite` (Documents or home as fallbacks).
    pub fn folder(&self) -> PathBuf {
        let folder = self.folder.trim();
        if !folder.is_empty() {
            return PathBuf::from(folder);
        }
        let dirs = directories::UserDirs::new();
        let base = dirs
            .as_ref()
            .and_then(|d| d.audio_dir().or(d.document_dir()).map(Path::to_path_buf))
            .or_else(|| dirs.as_ref().map(|d| d.home_dir().to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("SpeakWrite")
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SelectionConfig {
    pub restore_clipboard: bool,
    pub fallback_to_clipboard: bool,
    pub copy_timeout_ms: u64,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub linux_primary_selection: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlaybackConfig {
    pub speed: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DictationConfig {
    pub enabled: bool,
    pub hotkey: String,
    pub insert: InsertMode,
    pub trailing_space: bool,
    pub release_delay_ms: u64,
    pub device: String,
    pub model: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InsertMode {
    Type,
    Paste,
}

impl InsertMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Type => "type",
            Self::Paste => "paste",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct WindowVoicesConfig {
    pub enabled: bool,
    /// Config values of voices, as `PocketConfig::voice`; never empty strings.
    pub voices: Vec<String>,
    /// Window key -> rank in `voices`.
    #[serde(default)]
    pub assigned: BTreeMap<String, usize>,
}

impl WindowVoicesConfig {
    /// Puts `voice` at `rank`, or after the last voice when `rank` is past the end. `None`
    /// removes the voice at `rank`: its windows get a voice again at their next reading, the
    /// other windows keep theirs.
    pub fn set_voice(&mut self, rank: usize, voice: Option<String>) {
        match voice {
            Some(voice) if rank < self.voices.len() => self.voices[rank] = voice,
            Some(voice) => self.voices.push(voice),
            None if rank < self.voices.len() => {
                self.voices.remove(rank);
                self.assigned.retain(|_, assigned| *assigned != rank);
                for assigned in self.assigned.values_mut() {
                    if *assigned > rank {
                        *assigned -= 1;
                    }
                }
            }
            None => {}
        }
    }

    /// The list as stored in the config file.
    pub fn voices_value(&self) -> toml_edit::Item {
        toml_edit::value(toml_edit::Array::from_iter(self.voices.iter().map(String::as_str)))
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct TtsConfig {
    pub engine: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PocketConfig {
    /// `language::AUTO` or a model name.
    pub language: String,
    pub auto_languages: Vec<String>,
    pub voice: String,
    pub binary: String,
}

impl Default for Config {
    fn default() -> Self {
        toml::from_str(DEFAULT_CONFIG).expect("built-in default config is valid")
    }
}

impl Config {
    /// Reads the config file, creating it with the defaults on first launch.
    pub fn load_or_create(paths: &Paths) -> Result<Self> {
        let file = &paths.config_file;
        if !file.exists() {
            std::fs::write(file, DEFAULT_CONFIG)
                .with_context(|| format!("cannot write {}", file.display()))?;
        }
        let mut text = std::fs::read_to_string(file)
            .with_context(|| format!("cannot read {}", file.display()))?;
        let mut user: toml::Table =
            toml::from_str(&text).with_context(|| format!("invalid TOML in {}", file.display()))?;
        if needs_pause_migration(&user) {
            // Files from before the pause key: F10 stopped, it now pauses (Shift+F10 stops).
            tracing::info!("config: F10 becomes pause, Shift+F10 stop");
            save(paths, |doc| {
                doc["hotkeys"]["stop"] = toml_edit::value("Shift+F10");
                doc["hotkeys"]["pause"] = toml_edit::value("F10");
            })?;
            text = std::fs::read_to_string(file)?;
            user = toml::from_str(&text)?;
        }
        if needs_language_migration(&user) {
            // Files from before language detection read everything in French.
            tracing::info!("config: reading language becomes automatic (French, English)");
            save(paths, |doc| {
                doc["pocket"]["language"] = toml_edit::value(crate::language::AUTO);
                doc["pocket"]["auto_languages"] =
                    toml_edit::value(toml_edit::Array::from_iter(["french", "english"]));
                if let Some(mut key) = doc["pocket"].as_table_mut().and_then(|t| t.key_mut("auto_languages")) {
                    key.leaf_decor_mut().set_prefix(
                        "# Langues reconnues quand language = \"auto\" ; la première sert quand le texte\n\
                         # est trop court pour trancher.\n",
                    );
                }
            })?;
            text = std::fs::read_to_string(file)?;
            user = toml::from_str(&text)?;
        }
        if !user.contains_key("window_voices") {
            // Files from before voices per window: add the section, with its comments.
            tracing::info!("config: adding the [window_voices] section");
            let separator = if text.ends_with('\n') { "" } else { "\n" };
            text = format!("{text}{separator}{}", window_voices_section!());
            let staging = file.with_extension("toml.tmp");
            std::fs::write(&staging, &text).with_context(|| format!("cannot write {}", staging.display()))?;
            std::fs::rename(&staging, file).with_context(|| format!("cannot update {}", file.display()))?;
            user = toml::from_str(&text)?;
        }
        // Missing sections or keys fall back to the defaults.
        let mut merged: toml::Table = toml::from_str(DEFAULT_CONFIG)?;
        merge_tables(&mut merged, user);
        let mut config: Config = toml::Value::Table(merged)
            .try_into()
            .with_context(|| format!("invalid settings in {}", file.display()))?;
        let speed = config.playback.speed;
        let (min, max) = (crate::stretch::MIN_SPEED, crate::stretch::MAX_SPEED);
        if !(min..=max).contains(&speed) {
            tracing::warn!(speed, "playback speed out of range, clamped to {min}..{max}");
            config.playback.speed = speed.clamp(min, max);
        }
        config.pocket.check_languages();
        config.window_voices.voices.retain(|voice| !voice.trim().is_empty());
        Ok(config)
    }
}

impl PocketConfig {
    /// Drops unknown language names, so that a typo does not stop the engine.
    fn check_languages(&mut self) {
        use crate::language;
        self.auto_languages.retain(|name| {
            let known = language::is_known(name);
            if !known {
                tracing::warn!(%name, "unknown language in auto_languages, ignored");
            }
            known
        });
        if self.auto_languages.is_empty() {
            self.auto_languages.push("french".to_string());
        }
        if self.language != language::AUTO && !language::is_known(&self.language) {
            tracing::warn!(language = %self.language, "unknown reading language, using \"auto\"");
            self.language = language::AUTO.to_string();
        }
    }

    /// The languages whose engines run from the start: the first one is ready before the
    /// reader reports itself ready.
    pub fn startup_languages(&self) -> Vec<String> {
        if self.language == crate::language::AUTO {
            self.auto_languages.clone()
        } else {
            vec![self.language.clone()]
        }
    }

    /// The `--default-voice` argument: a built-in voice name, or a file resolved against the
    /// config directory. `None` for the model's own default.
    pub fn voice_argument(&self, paths: &Paths) -> Result<Option<OsString>> {
        let voice = self.voice.trim();
        if voice.is_empty() {
            return Ok(None);
        }
        if crate::voices::is_builtin(voice) {
            return Ok(Some(voice.into()));
        }
        Ok(Some(prepared_voice_file(paths, voice)?.into_os_string()))
    }
}

/// The file to clone for a voice that is not built in: an exported voice as is, a recording
/// reduced to the best 25 s of speech (cached). Relative paths start at the config directory.
pub fn prepared_voice_file(paths: &Paths, voice: &str) -> Result<PathBuf> {
    let path = Path::new(voice.trim());
    let path = if path.is_absolute() { path.to_path_buf() } else { paths.config_dir.join(path) };
    if !path.is_file() {
        bail!("voice file not found: {}", path.display());
    }
    crate::voiceprep::prepared_voice(&path, &paths.voice_cache_dir)
}

/// Changes settings in the config file, keeping the user's comments and layout.
pub fn save(paths: &Paths, edit: impl FnOnce(&mut toml_edit::DocumentMut)) -> Result<()> {
    let file = &paths.config_file;
    let text = std::fs::read_to_string(file).unwrap_or_else(|_| DEFAULT_CONFIG.to_string());
    let mut document: toml_edit::DocumentMut =
        text.parse().with_context(|| format!("invalid TOML in {}", file.display()))?;
    edit(&mut document);
    // Write then rename: the file is never left half-written.
    let staging = file.with_extension("toml.tmp");
    std::fs::write(&staging, document.to_string())
        .with_context(|| format!("cannot write {}", staging.display()))?;
    std::fs::rename(&staging, file).with_context(|| format!("cannot update {}", file.display()))
}

/// Stores the voices per window in the config file, keeping its comments.
pub fn save_window_voices(paths: &Paths, config: &WindowVoicesConfig) -> Result<()> {
    save(paths, |doc| {
        let Some(section) = window_voices_section(doc) else { return };
        section.insert("enabled", toml_edit::value(config.enabled));
        section.insert("voices", config.voices_value());
        if let Some(assigned) = window_assignments(doc) {
            assigned.clear();
            for (key, &rank) in &config.assigned {
                assigned.insert(key, toml_edit::value(rank as i64));
            }
        }
    })
}

/// The `[window_voices]` section of the config file, created when missing (as a table:
/// indexing would create an inline one).
fn window_voices_section(doc: &mut toml_edit::DocumentMut) -> Option<&mut dyn toml_edit::TableLike> {
    doc.entry("window_voices").or_insert(toml_edit::table()).as_table_like_mut()
}

/// The `[window_voices.assigned]` table of the config file, created when missing.
pub fn window_assignments(doc: &mut toml_edit::DocumentMut) -> Option<&mut dyn toml_edit::TableLike> {
    window_voices_section(doc)?.entry("assigned").or_insert(toml_edit::table()).as_table_like_mut()
}

/// Speeds are stored with two decimals: 1.1, not 1.100000023841858.
pub fn speed_value(speed: f32) -> toml_edit::Item {
    toml_edit::value((speed as f64 * 100.0).round() / 100.0)
}

/// The old default bound F10 to stop and had no pause key.
fn needs_pause_migration(user: &toml::Table) -> bool {
    let Some(hotkeys) = user.get("hotkeys").and_then(toml::Value::as_table) else {
        return false;
    };
    hotkeys.get("pause").is_none() && hotkeys.get("stop").and_then(toml::Value::as_str) == Some("F10")
}

/// Before language detection, `language` was the only key and defaulted to French.
fn needs_language_migration(user: &toml::Table) -> bool {
    let Some(pocket) = user.get("pocket").and_then(toml::Value::as_table) else {
        return false;
    };
    pocket.get("auto_languages").is_none()
        && pocket.get("language").and_then(toml::Value::as_str) == Some("french")
}

fn merge_tables(base: &mut toml::Table, overlay: toml::Table) {
    for (key, value) in overlay {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(base_sub)), toml::Value::Table(sub)) => {
                merge_tables(base_sub, sub)
            }
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

/// Standard per-OS locations:
/// - Windows: `%APPDATA%\SpeakWrite\config`, `%LOCALAPPDATA%\SpeakWrite\data`
/// - macOS: `~/Library/Application Support/SpeakWrite`
/// - Linux: `~/.config/speakwrite`, `~/.local/share/speakwrite`
#[derive(Debug, Clone)]
pub struct Paths {
    pub config_dir: PathBuf,
    pub config_file: PathBuf,
    pub voices_dir: PathBuf,
    /// Voices prepared for cloning (derived from `voices_dir`, safe to delete).
    pub voice_cache_dir: PathBuf,
    pub log_dir: PathBuf,
    pub bin_dir: PathBuf,
}

impl Paths {
    pub fn new() -> Result<Self> {
        let dirs = directories::ProjectDirs::from("", "", "SpeakWrite")
            .context("cannot determine the user's home directory")?;
        let config_dir = dirs.config_dir().to_path_buf();
        let data_dir = dirs.data_local_dir().to_path_buf();
        let paths = Self {
            config_file: config_dir.join("config.toml"),
            voices_dir: config_dir.join("voices"),
            voice_cache_dir: data_dir.join("voice-cache"),
            config_dir,
            log_dir: data_dir.join("logs"),
            bin_dir: data_dir.join("bin"),
        };
        for dir in [&paths.config_dir, &paths.voices_dir, &paths.voice_cache_dir, &paths.log_dir, &paths.bin_dir] {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("cannot create {}", dir.display()))?;
        }
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_parse() {
        let config = Config::default();
        assert_eq!(config.hotkeys.read, "F9");
        assert_eq!(config.interface.language, UiLanguage::French);
        assert_eq!(config.tts.engine, "pocket");
        assert!(config.pronunciation.is_empty());
    }

    #[test]
    fn pause_migration() {
        let old: toml::Table = toml::from_str("[hotkeys]\nread = \"F9\"\nstop = \"F10\"\n").unwrap();
        assert!(needs_pause_migration(&old));
        let custom: toml::Table = toml::from_str("[hotkeys]\nstop = \"F12\"\n").unwrap();
        assert!(!needs_pause_migration(&custom));
        let current: toml::Table = toml::from_str(DEFAULT_CONFIG).unwrap();
        assert!(!needs_pause_migration(&current));
    }

    #[test]
    fn language_migration() {
        let old: toml::Table = toml::from_str("[pocket]\nlanguage = \"french\"\nvoice = \"\"\n").unwrap();
        assert!(needs_language_migration(&old));
        let chosen: toml::Table =
            toml::from_str("[pocket]\nlanguage = \"french\"\nauto_languages = [\"french\"]\n").unwrap();
        assert!(!needs_language_migration(&chosen));
        let current: toml::Table = toml::from_str(DEFAULT_CONFIG).unwrap();
        assert!(!needs_language_migration(&current));
        let config = Config::default();
        assert_eq!(config.pocket.language, crate::language::AUTO);
        assert_eq!(config.pocket.startup_languages(), ["french", "english"]);
    }

    #[test]
    fn edits_keep_comments() {
        let mut document: toml_edit::DocumentMut = DEFAULT_CONFIG.parse().unwrap();
        document["playback"]["speed"] = speed_value(1.1);
        document["pocket"]["voice"] = toml_edit::value("voices/ma voix.wav");
        let text = document.to_string();
        assert!(text.contains("speed = 1.1\n"));
        assert!(text.contains(r#"voice = "voices/ma voix.wav""#));
        assert!(text.contains("# Vitesse de lecture"));
        let config: Config = toml::from_str(&text).unwrap();
        assert_eq!(config.playback.speed, 1.1);
    }

    #[test]
    fn interface_language_added_to_older_files() {
        let mut document: toml_edit::DocumentMut = "[playback]\nspeed = 1.0\n".parse().unwrap();
        document["interface"]["language"] = toml_edit::value(UiLanguage::English.as_str());
        let user: toml::Table = toml::from_str(&document.to_string()).unwrap();
        let mut merged: toml::Table = toml::from_str(DEFAULT_CONFIG).unwrap();
        merge_tables(&mut merged, user);
        let config: Config = toml::Value::Table(merged).try_into().unwrap();
        assert_eq!(config.interface.language, UiLanguage::English);
    }

    #[test]
    fn window_voices_section() {
        let config = Config::default();
        assert!(!config.window_voices.enabled);
        assert_eq!(config.window_voices.voices, ["estelle", "charles", "cosette", "marius"]);
        assert!(config.window_voices.assigned.is_empty());

        // Appended to an older file, then filled by the app.
        let old = "[playback]\nspeed = 1.0\n";
        let text = format!("{old}{}", window_voices_section!());
        let mut document: toml_edit::DocumentMut = text.parse().unwrap();
        document["window_voices"]["enabled"] = toml_edit::value(true);
        window_assignments(&mut document).unwrap().insert("Terminal — ✳ Fil \"A\"", toml_edit::value(1));
        let text = document.to_string();
        assert!(text.contains("# Une voix par fenêtre"));
        assert!(text.contains("[window_voices.assigned]\n'Terminal — ✳ Fil \"A\"' = 1\n"), "{text}");
        let mut merged: toml::Table = toml::from_str(DEFAULT_CONFIG).unwrap();
        merge_tables(&mut merged, toml::from_str(&text).unwrap());
        let config: Config = toml::Value::Table(merged).try_into().unwrap();
        assert!(config.window_voices.enabled);
        assert_eq!(config.window_voices.assigned["Terminal — ✳ Fil \"A\""], 1);
    }

    #[test]
    fn window_voices_removed_keep_the_other_windows() {
        let mut config = Config::default().window_voices;
        config.assigned = BTreeMap::from([("A".into(), 0), ("B".into(), 1), ("C".into(), 2), ("D".into(), 3)]);
        config.set_voice(1, None);
        assert_eq!(config.voices, ["estelle", "cosette", "marius"]);
        assert_eq!(config.assigned, BTreeMap::from([("A".into(), 0), ("C".into(), 1), ("D".into(), 2)]));
        config.set_voice(0, Some("voices/moi.wav".into()));
        config.set_voice(9, Some("jean".into()));
        assert_eq!(config.voices, ["voices/moi.wav", "cosette", "marius", "jean"]);
        config.set_voice(9, None);
        assert_eq!(config.voices.len(), 4);
    }

    #[test]
    fn window_assignments_without_the_section() {
        let mut document: toml_edit::DocumentMut = "[playback]\nspeed = 1.0\n".parse().unwrap();
        window_assignments(&mut document).unwrap().insert("Notes", toml_edit::value(2));
        let text = document.to_string();
        assert!(text.contains("[window_voices.assigned]\nNotes = 2\n"), "{text}");
        window_assignments(&mut document).unwrap().clear();
        let user: toml::Table = toml::from_str(&document.to_string()).unwrap();
        assert!(user["window_voices"]["assigned"].as_table().unwrap().is_empty());
    }

    #[test]
    fn partial_user_file_keeps_defaults() {
        let mut merged: toml::Table = toml::from_str(DEFAULT_CONFIG).unwrap();
        let user: toml::Table =
            toml::from_str("[hotkeys]\nread = \"F8\"\n[pronunciation]\nOTAN = \"otane\"\n").unwrap();
        merge_tables(&mut merged, user);
        let config: Config = toml::Value::Table(merged).try_into().unwrap();
        assert_eq!(config.hotkeys.read, "F8");
        assert_eq!(config.hotkeys.stop, "Shift+F10");
        assert_eq!(config.hotkeys.pause, "F10");
        assert_eq!(config.pronunciation["OTAN"], "otane");
        assert_eq!(config.interface.language, UiLanguage::French);
    }
}
