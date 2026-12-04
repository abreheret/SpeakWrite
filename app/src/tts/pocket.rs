//! Kyutai Pocket TTS, through its official local server (`pocket-tts serve`).
//!
//! The server loads the model once and streams a WAV while generating; closing the connection
//! stops the generation, which is how a reading is cancelled.
//!
//! Each request may name another voice than the server's default (voices per window), through
//! `voice_url`: a built-in voice name, or the URL of a voice file. pocket-tts keeps what it
//! downloads in `~/.cache/pocket_tts/<sha256 of the URL>.<extension>` and never fetches a URL
//! again once it is there (checked with pocket-tts 3.3.0). Cloned voices are therefore
//! exported once per language to `.safetensors` (the voice state, ready to use: switching
//! voices takes ~30 ms instead of ~3 s for a recording) and put in that cache under a fixed
//! URL that is never fetched. A local HTTP server would do the same but on a new port at each
//! start, so under a new URL: 15 MB more in the cache per voice, language and start.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

use super::{AudioChunk, TtsEngine, install, wav};
use crate::config::{Paths, PocketConfig};

/// First launch downloads the model weights (a few hundred MB).
const STARTUP_TIMEOUT: Duration = Duration::from_secs(15 * 60);

pub struct PocketTts {
    child: Child,
    language: String,
    base_url: String,
    agent: ureq::Agent,
    log_path: PathBuf,
    ready: bool,
    binary: PathBuf,
    paths: Paths,
    /// Config value of the voice the server reads with when a request names none.
    default_voice: String,
}

impl PocketTts {
    /// Starts the server of `language` (a model name, see `pocket-tts serve --help`)
    /// without waiting for it to load: see [`TtsEngine::wait_ready`].
    pub fn spawn(config: &PocketConfig, language: &str, paths: &Paths) -> Result<Self> {
        let binary = binary(config, paths)?;
        let port = free_port()?;
        let log_path = paths.log_dir.join(format!("pocket-tts-{language}.log"));
        let log = std::fs::File::create(&log_path)
            .with_context(|| format!("cannot create {}", log_path.display()))?;

        let mut command = Command::new(&binary);
        command
            .arg("serve")
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["--language", language]);
        if let Some(voice) = config.voice_argument(paths)? {
            tracing::info!(voice = %voice.to_string_lossy(), "voice");
            command.arg("--default-voice").arg(&voice);
        }
        if let Some(hf_home) = default_hf_home() {
            command.env("HF_HOME", hf_home);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log));
        tracing::info!(binary = %binary.display(), port, language, "starting pocket-tts");
        let child = crate::process::spawn_tied(&mut command)
            .with_context(|| format!("cannot start {}", binary.display()))?;

        let agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(2)))
            .build()
            .new_agent();
        Ok(Self {
            child,
            language: language.to_string(),
            base_url: format!("http://127.0.0.1:{port}"),
            agent,
            log_path,
            ready: false,
            binary,
            paths: paths.clone(),
            default_voice: config.voice.trim().to_string(),
        })
    }

    /// `voice_url` for `voice`, `None` for the server's default voice.
    fn voice_url(&self, voice: Option<&str>) -> Result<Option<String>> {
        match voice.map(str::trim) {
            None | Some("") => Ok(None),
            Some(voice) if voice == self.default_voice => Ok(None),
            Some(voice) => voice_url(&self.binary, &self.paths, &self.language, voice).map(Some),
        }
    }

    fn request(&self, text: &str, voice_url: Option<&str>) -> Result<ureq::Body> {
        let url = format!("{}/tts", self.base_url);
        let response = match voice_url {
            Some(voice_url) => self.agent.post(url).send_form([("text", text), ("voice_url", voice_url)]),
            None => self.agent.post(url).send_form([("text", text)]),
        };
        Ok(response.context("pocket-tts request failed")?.into_body())
    }
}

/// The pocket-tts executable: the configured one, or the pinned release (downloaded once).
fn binary(config: &PocketConfig, paths: &Paths) -> Result<PathBuf> {
    match config.binary.trim() {
        "" => install::ensure_binary(&paths.bin_dir),
        path => Ok(PathBuf::from(path)),
    }
}

/// Gets `voice` ready for the `language` server ahead of its first use, so that reading with
/// it does not wait for the export (about 2 s per cloned voice and language).
pub fn prepare_voice(config: &PocketConfig, paths: &Paths, language: &str, voice: &str) -> Result<()> {
    voice_url(&binary(config, paths)?, paths, language, voice.trim()).map(drop)
}

/// What a request sends as `voice_url` to read with `voice` (a config value, not empty).
fn voice_url(binary: &Path, paths: &Paths, language: &str, voice: &str) -> Result<String> {
    if crate::voices::is_builtin(voice) {
        return Ok(voice.to_string());
    }
    let prepared = crate::config::prepared_voice_file(paths, voice)?;
    let state = if is_safetensors(&prepared) {
        prepared // exported by the user: used as is, as with --default-voice
    } else {
        export_voice(binary, language, &prepared, &paths.voice_cache_dir)?
    };
    cached_url(&state)
}

fn is_safetensors(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("safetensors"))
}

/// The voice state of a prepared recording for the `language` model, exported once (cached
/// next to the prepared recordings, whose names already change with their source).
fn export_voice(binary: &Path, language: &str, prepared: &Path, cache_dir: &Path) -> Result<PathBuf> {
    let stem = prepared.file_stem().context("voice file without a name")?.to_string_lossy();
    let exported = cache_dir.join(format!("{stem}-{language}-{}.safetensors", install::VERSION));
    if exported.is_file() {
        return Ok(exported);
    }
    let started = Instant::now();
    let staging = cache_dir.join(format!("{stem}-{language}.{}.partial.safetensors", unique()));
    let mut command = Command::new(binary);
    command
        .args(["export-voice", "--language", language])
        .arg(prepared)
        .arg(&staging)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if let Some(hf_home) = default_hf_home() {
        command.env("HF_HOME", hf_home);
    }
    let output = crate::process::spawn_tied(&mut command)
        .with_context(|| format!("cannot start {}", binary.display()))?
        .wait_with_output()?;
    if !output.status.success() || !staging.is_file() {
        let _ = std::fs::remove_file(&staging);
        let log = String::from_utf8_lossy(&output.stderr);
        let lines: Vec<&str> = log.lines().collect();
        bail!(
            "pocket-tts export-voice ({language}) failed ({}):\n{}",
            output.status,
            lines[lines.len().saturating_sub(15)..].join("\n")
        );
    }
    std::fs::rename(&staging, &exported)
        .with_context(|| format!("cannot write {}", exported.display()))?;
    tracing::info!(
        voice = %prepared.display(),
        language,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "voice exported"
    );
    Ok(exported)
}

/// Puts a voice file in the pocket-tts download cache under a URL of its own, and returns the
/// URL. The host does not exist: pocket-tts finds the file in its cache and never fetches it.
fn cached_url(file: &Path) -> Result<String> {
    let metadata = std::fs::metadata(file).with_context(|| format!("voice file not found: {}", file.display()))?;
    // A new URL when the file changes: pocket-tts would otherwise keep the old one.
    let key = format!("{}|{}|{:?}", file.display(), metadata.len(), metadata.modified().ok());
    let extension = file.extension().map_or_else(String::new, |e| e.to_string_lossy().to_lowercase());
    let url = format!("http://speakwrite.invalid/voices/{}.{extension}", &hex(&Sha256::digest(key.as_bytes()))[..16]);

    let cache_dir = pocket_cache_dir().context("cannot find the home directory")?;
    let cached = cache_dir.join(format!("{}.{extension}", hex(&Sha256::digest(url.as_bytes()))));
    if std::fs::metadata(&cached).is_ok_and(|m| m.len() == metadata.len()) {
        return Ok(url);
    }
    std::fs::create_dir_all(&cache_dir).with_context(|| format!("cannot create {}", cache_dir.display()))?;
    // A link saves the space of a copy (15 MB per voice and language) on the same volume.
    let staging = cache_dir.join(format!(".speakwrite-{}.partial", unique()));
    if std::fs::hard_link(file, &staging).is_err() {
        std::fs::copy(file, &staging)
            .with_context(|| format!("cannot copy {} to {}", file.display(), staging.display()))?;
    }
    std::fs::rename(&staging, &cached).with_context(|| format!("cannot write {}", cached.display()))?;
    tracing::debug!(file = %file.display(), %url, "voice put in the pocket-tts cache");
    Ok(url)
}

/// Where pocket-tts keeps what it downloads, whatever the OS.
fn pocket_cache_dir() -> Option<PathBuf> {
    Some(directories::UserDirs::new()?.home_dir().join(".cache").join("pocket_tts"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A suffix for temporary files: two threads may export the same voice at once.
fn unique() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!("{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed))
}

impl TtsEngine for PocketTts {
    fn wait_ready(&mut self) -> Result<()> {
        if self.ready {
            return Ok(());
        }
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        let health = format!("{}/health", self.base_url);
        loop {
            if let Some(status) = self.child.try_wait()? {
                bail!("pocket-tts ({}) exited ({status}):\n{}", self.language, log_tail(&self.log_path));
            }
            if self.agent.get(&health).call().is_ok() {
                tracing::info!(language = %self.language, "pocket-tts ready");
                self.ready = true;
                return Ok(());
            }
            if Instant::now() > deadline {
                bail!(
                    "pocket-tts ({}) not ready after {STARTUP_TIMEOUT:?}:\n{}",
                    self.language,
                    log_tail(&self.log_path)
                );
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    fn is_ready(&self) -> bool {
        self.ready
    }
    fn synthesize(
        &mut self,
        text: &str,
        voice: Option<&str>,
        is_cancelled: &dyn Fn() -> bool,
        on_audio: &mut dyn FnMut(AudioChunk),
    ) -> Result<()> {
        // A voice that cannot be used is not worth a silent reading: the default one reads.
        let voice_url = self.voice_url(voice).unwrap_or_else(|e| {
            tracing::error!(voice = voice.unwrap_or_default(), "cannot use this voice, reading with the default one: {e:#}");
            None
        });
        let response = match voice_url.as_deref().map(|url| self.request(text, Some(url))) {
            Some(Ok(response)) => response,
            Some(Err(e)) => {
                tracing::error!(voice = voice.unwrap_or_default(), "{e:#}, reading with the default voice");
                self.request(text, None)?
            }
            None => self.request(text, None)?,
        };
        let mut body = response.into_reader();
        let format = wav::read_header(&mut body)?;

        let mut buffer = vec![0u8; 8192];
        let mut pending: Vec<u8> = Vec::new();
        loop {
            if is_cancelled() {
                // Dropping the reader closes the connection: the server stops generating.
                return Ok(());
            }
            let n = body.read(&mut buffer).context("pocket-tts stream interrupted")?;
            if n == 0 {
                return Ok(());
            }
            pending.extend_from_slice(&buffer[..n]);
            let mut samples = Vec::new();
            let used = wav::decode(&format, &pending, &mut samples);
            pending.drain(..used);
            if !samples.is_empty() {
                on_audio(AudioChunk {
                    sample_rate: format.sample_rate,
                    channels: format.channels,
                    samples,
                });
            }
        }
    }
}

impl Drop for PocketTts {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The Hugging Face cache, given explicitly to pocket-tts when `HF_HOME` is not set.
///
/// pocket-tts finds the cache, and the login token needed by voice cloning, through `HOME`,
/// which Windows does not define for apps started from the Explorer or at login. Without it,
/// a cloned voice fails to load. Same place as the default of the hf-hub crate used for dictation.
fn default_hf_home() -> Option<PathBuf> {
    if std::env::var_os("HF_HOME").is_some() {
        return None;
    }
    let home = directories::UserDirs::new()?.home_dir().to_path_buf();
    Some(home.join(".cache").join("huggingface"))
}

fn free_port() -> Result<u16> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").context("no free local port")?;
    Ok(listener.local_addr()?.port())
}

fn log_tail(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(15)..].join("\n")
}
