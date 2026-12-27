use kyuutube_audio_spike::{
    local_media, AudioEngine, AudioFxConfig, LoopbackStreamProxy, RemoteMedia, Snapshot,
    StreamCacheTarget, StreamRefreshFn, TEMPO_MAX, TEMPO_MIN,
};
use std::{marker::PhantomData, path::Path, sync::Mutex};
use tauri::Runtime;

use crate::{
    models::{
        validate_loopback_stream_url, ApplyFxRequest, LoadFileRequest, LoadUrlRequest, MuteRequest,
        NativeSnapshotResponse, NowPlayingMetadata, PauseRequest, SeekRequest,
        UpdateMetadataRequest, VolumeRequest,
    },
    KokisAudio,
};

/// Transport abstraction between [`MobileAudioEngine`] and the platform-native playback plugin.
/// Implemented by [`KokisAudio`] on mobile/desktop and by mock bridges in host unit tests.
pub trait NativeAudioBridge: Send + Sync {
    fn load_url(&self, req: LoadUrlRequest) -> Result<(), String>;
    fn load_file(&self, req: LoadFileRequest) -> Result<(), String>;
    fn update_metadata(&self, req: UpdateMetadataRequest) -> Result<(), String>;
    fn stop(&self) -> Result<(), String>;
    fn pause(&self, req: PauseRequest) -> Result<(), String>;
    fn seek(&self, req: SeekRequest) -> Result<(), String>;
    fn set_volume(&self, req: VolumeRequest) -> Result<(), String>;
    fn set_mute(&self, req: MuteRequest) -> Result<(), String>;
    fn apply_fx(&self, req: ApplyFxRequest) -> Result<(), String>;
    fn get_snapshot(&self) -> Result<NativeSnapshotResponse, String>;
}

fn default_audio_output() -> &'static str {
    #[cfg(target_os = "android")]
    {
        "android-media3"
    }
    #[cfg(target_os = "ios")]
    {
        "ios-avplayer"
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        "mobile-native"
    }
}

/// Orchestrates Rust's authenticated [`LoopbackStreamProxy`], FX state, and Now Playing metadata
/// over a native mobile playback plugin ([`KokisAudio`]).
pub struct MobileAudioEngine<R: Runtime, B: NativeAudioBridge = KokisAudio<R>> {
    proxy: LoopbackStreamProxy,
    bridge: B,
    fx: Mutex<AudioFxConfig>,
    metadata: Mutex<Option<NowPlayingMetadata>>,
    _runtime: PhantomData<fn() -> R>,
}

impl<R: Runtime> MobileAudioEngine<R, KokisAudio<R>> {
    pub fn new(handle: KokisAudio<R>) -> Result<Self, String> {
        Self::with_bridge(handle)
    }
}

impl<R: Runtime, B: NativeAudioBridge> MobileAudioEngine<R, B> {
    pub fn with_bridge(bridge: B) -> Result<Self, String> {
        let proxy = LoopbackStreamProxy::start()?;
        Ok(Self {
            proxy,
            bridge,
            fx: Mutex::new(AudioFxConfig::default()),
            metadata: Mutex::new(None),
            _runtime: PhantomData,
        })
    }

    pub fn bridge(&self) -> &B {
        &self.bridge
    }

    fn resolve_metadata(
        &self,
        metadata: Option<NowPlayingMetadata>,
    ) -> Option<NowPlayingMetadata> {
        match metadata {
            Some(meta) => {
                if let Ok(mut guard) = self.metadata.lock() {
                    *guard = Some(meta.clone());
                }
                Some(meta)
            }
            None => self.metadata.lock().ok().and_then(|guard| guard.clone()),
        }
    }

    pub fn set_now_playing_metadata(&self, metadata: NowPlayingMetadata) -> Result<(), String> {
        if let Ok(mut guard) = self.metadata.lock() {
            *guard = Some(metadata.clone());
        }
        self.bridge
            .update_metadata(UpdateMetadataRequest { metadata })
    }

    pub fn load_file_with_metadata(
        &self,
        path: &Path,
        metadata: Option<NowPlayingMetadata>,
    ) -> Result<(), String> {
        let resolved = local_media(path)?;
        let path_str = resolved
            .to_str()
            .ok_or_else(|| "Local media path must be valid UTF-8".to_string())?
            .to_owned();
        self.proxy.stop();
        let effective_metadata = self.resolve_metadata(metadata);
        self.bridge.load_file(LoadFileRequest {
            path: path_str,
            metadata: effective_metadata,
            start_paused: false,
        })
    }

    pub fn load_stream_with_metadata(
        &self,
        media: &RemoteMedia,
        refresh: Option<StreamRefreshFn>,
        cache_target: Option<StreamCacheTarget>,
        metadata: Option<NowPlayingMetadata>,
    ) -> Result<(), String> {
        let proxied = self.proxy.register_stream(media, refresh, cache_target)?;
        if let Err(err) = validate_loopback_stream_url(&proxied.url) {
            self.proxy.stop();
            return Err(err);
        }
        let effective_metadata = self.resolve_metadata(metadata);
        if let Err(err) = self.bridge.load_url(LoadUrlRequest {
            url: proxied.url,
            metadata: effective_metadata,
            start_paused: false,
        }) {
            self.proxy.stop();
            return Err(err);
        }
        Ok(())
    }
}

impl<R: Runtime, B: NativeAudioBridge> AudioEngine for MobileAudioEngine<R, B> {
    fn load_file(&self, path: &Path) -> Result<(), String> {
        self.load_file_with_metadata(path, None)
    }

    fn load_stream_with_options(
        &self,
        media: &RemoteMedia,
        refresh: Option<StreamRefreshFn>,
        cache_target: Option<StreamCacheTarget>,
    ) -> Result<(), String> {
        self.load_stream_with_metadata(media, refresh, cache_target, None)
    }

    fn stop(&self) -> Result<(), String> {
        self.proxy.stop();
        if let Ok(mut guard) = self.metadata.lock() {
            *guard = None;
        }
        self.bridge.stop()
    }

    fn pause(&self, paused: bool) -> Result<(), String> {
        self.bridge.pause(PauseRequest { paused })
    }

    fn set_mute(&self, muted: bool) -> Result<(), String> {
        self.bridge.set_mute(MuteRequest { muted })
    }

    fn set_gapless(&self, enabled: bool) -> Result<(), String> {
        let mut next = self
            .fx
            .lock()
            .map_err(|_| "Audio FX state unavailable".to_string())?
            .clone();
        next.gapless = enabled;
        self.bridge.apply_fx(ApplyFxRequest::from(&next))?;
        if let Ok(mut guard) = self.fx.lock() {
            *guard = next;
        }
        Ok(())
    }

    fn set_speed(&self, tempo: f64) -> Result<(), String> {
        if !tempo.is_finite() || !(TEMPO_MIN..=TEMPO_MAX).contains(&tempo) {
            return Err("Tempo must be finite and between 0.5 and 2.0".into());
        }
        let mut next = self
            .fx
            .lock()
            .map_err(|_| "Audio FX state unavailable".to_string())?
            .clone();
        next.tempo = tempo;
        self.bridge.apply_fx(ApplyFxRequest::from(&next))?;
        if let Ok(mut guard) = self.fx.lock() {
            *guard = next;
        }
        Ok(())
    }

    fn apply_fx(&self, fx: &AudioFxConfig) -> Result<(), String> {
        let clean = fx.sanitized();
        self.bridge.apply_fx(ApplyFxRequest::from(&clean))?;
        if let Ok(mut guard) = self.fx.lock() {
            *guard = clean;
        }
        Ok(())
    }

    fn seek(&self, seconds: f64) -> Result<(), String> {
        if !seconds.is_finite() || seconds < 0.0 {
            return Err("Seek position must be finite and nonnegative".into());
        }
        self.bridge.seek(SeekRequest { seconds })
    }

    fn volume(&self, value: f64) -> Result<(), String> {
        if !value.is_finite() || !(0.0..=100.0).contains(&value) {
            return Err("Volume must be between 0 and 100".into());
        }
        self.bridge.set_volume(VolumeRequest { volume: value })
    }

    fn snapshot(&self) -> Snapshot {
        let proxy_error = self.proxy.stream_error();
        match self.bridge.get_snapshot() {
            Ok(native) => native.into_snapshot(proxy_error),
            Err(err) => Snapshot {
                position_seconds: None,
                duration_seconds: None,
                paused: true,
                audio_output: default_audio_output().to_string(),
                eof_reached: false,
                muted: false,
                volume: None,
                stream_error: proxy_error.or(Some(err)),
            },
        }
    }
}
