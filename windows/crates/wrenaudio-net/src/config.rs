use crate::NetError;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use wrenaudio_audio::available_preset;
use wrenaudio_protocol::{CodecPreset, IdentityKeypair};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverrideMode {
    #[default]
    Auto,
    ForceOn,
    Muted,
}

impl OverrideMode {
    pub fn permits(self, demand: bool) -> bool {
        match self {
            Self::Auto => demand,
            Self::ForceOn => true,
            Self::Muted => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedPhone {
    pub id: String,
    pub name: String,
    pub public_key_b64: String,
    pub paired_at_unix: u64,
}

impl PairedPhone {
    pub fn from_key(key: [u8; 32], name: String) -> Self {
        // Ed25519 public-key fingerprint, defined by the protocol for device IDs.
        Self {
            id: fingerprint(&key),
            name,
            public_key_b64: URL_SAFE_NO_PAD.encode(key),
            paired_at_unix: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        }
    }

    pub fn public_key(&self) -> Option<[u8; 32]> {
        URL_SAFE_NO_PAD
            .decode(&self.public_key_b64)
            .ok()?
            .try_into()
            .ok()
    }
}

fn fingerprint(key: &[u8; 32]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(&Sha256::digest(key)[..8])
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub pc_name: String,
    pub tcp_port: u16,
    pub udp_port: u16,
    pub mic_render_endpoint_id: Option<String>,
    pub mic_capture_endpoint_id: Option<String>,
    pub speaker_render_endpoint_id: Option<String>,
    pub speaker_capture_endpoint_id: Option<String>,
    pub codec_preset: CodecPreset,
    pub mic_gain_db: f32,
    pub noise_gate_db: f32,
    pub noise_suppression: bool,
    pub mic_idle_timeout_ms: u64,
    pub speaker_idle_timeout_ms: u64,
    pub sync_speaker_volume: bool,
    pub start_minimized: bool,
    pub mic_override: OverrideMode,
    pub speaker_override: OverrideMode,
    pub paired_phones: Vec<PairedPhone>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let pc_name = std::env::var("COMPUTERNAME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "WrenAudio PC".into());
        Self {
            pc_name,
            tcp_port: 48120,
            udp_port: 48121,
            mic_render_endpoint_id: None,
            mic_capture_endpoint_id: None,
            speaker_render_endpoint_id: None,
            speaker_capture_endpoint_id: None,
            codec_preset: available_preset(CodecPreset::Opus10ms),
            mic_gain_db: 0.0,
            noise_gate_db: -55.0,
            noise_suppression: true,
            mic_idle_timeout_ms: 2000,
            speaker_idle_timeout_ms: 4000,
            sync_speaker_volume: true,
            start_minimized: false,
            mic_override: OverrideMode::Auto,
            speaker_override: OverrideMode::Auto,
            paired_phones: Vec::new(),
        }
    }
}

impl AppConfig {
    pub(crate) fn normalize(&mut self) {
        self.codec_preset = available_preset(self.codec_preset);
        self.mic_gain_db = finite(self.mic_gain_db, -12.0, 24.0, 0.0);
        self.noise_gate_db = finite(self.noise_gate_db, -100.0, 0.0, -55.0);
    }
}

fn finite(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

#[derive(Clone, Debug)]
pub struct ConfigStore {
    directory: PathBuf,
}

impl ConfigStore {
    pub fn roaming() -> Result<Self, NetError> {
        let base =
            directories::BaseDirs::new().ok_or(NetError::Config("no application data path"))?;
        Ok(Self::new(base.data_dir().join("WrenAudio")))
    }

    pub fn new(directory: PathBuf) -> Self {
        Self { directory }
    }

    pub fn load_config(&self) -> Result<AppConfig, NetError> {
        let mut config = match fs::read_to_string(self.directory.join("config.toml")) {
            Ok(text) => toml::from_str::<AppConfig>(&text)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => AppConfig::default(),
            Err(e) => return Err(e.into()),
        };
        config.normalize();
        Ok(config)
    }

    pub fn save_config(&self, config: &AppConfig) -> Result<(), NetError> {
        self.write("config.toml", toml::to_string_pretty(config)?.as_bytes())
    }

    pub fn load_identity(&self) -> Result<IdentityKeypair, NetError> {
        let path = self.directory.join("identity.json");
        match fs::read(&path) {
            Ok(text) => {
                let file: StoredIdentity = serde_json::from_slice(&text)?;
                let seed = URL_SAFE_NO_PAD
                    .decode(file.seed_b64)
                    .ok()
                    .and_then(|v| v.try_into().ok())
                    .ok_or(NetError::Config("invalid Ed25519 seed"))?;
                Ok(IdentityKeypair::from_bytes(&seed))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let key = IdentityKeypair::generate();
                self.save_identity(&key)?;
                Ok(key)
            }
            Err(e) => Err(e.into()),
        }
    }

    pub fn save_identity(&self, key: &IdentityKeypair) -> Result<(), NetError> {
        let file = StoredIdentity {
            seed_b64: URL_SAFE_NO_PAD.encode(key.to_bytes()),
        };
        self.write("identity.json", &serde_json::to_vec_pretty(&file)?)
    }

    fn write(&self, name: &str, contents: &[u8]) -> Result<(), NetError> {
        use std::io::Write;
        fs::create_dir_all(&self.directory)?;
        let dest = self.directory.join(name);
        let temp = self
            .directory
            .join(format!(".{name}.{:016x}.tmp", rand::random::<u64>()));
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp)?;
        let result = file.write_all(contents).and_then(|()| file.sync_all());
        drop(file);
        if let Err(e) = result.and_then(|()| replace(&temp, &dest)) {
            let _ = fs::remove_file(temp);
            return Err(e.into());
        }
        Ok(())
    }
}

fn replace(temp: &Path, dest: &Path) -> io::Result<()> {
    fs::rename(temp, dest)
}

#[derive(Serialize, Deserialize)]
struct StoredIdentity {
    seed_b64: String,
}
