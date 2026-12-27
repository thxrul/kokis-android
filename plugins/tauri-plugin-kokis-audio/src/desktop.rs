use serde::de::DeserializeOwned;
use std::marker::PhantomData;
use tauri::{plugin::PluginApi, AppHandle, Runtime};

use crate::{
    engine::NativeAudioBridge,
    models::{
        ApplyFxRequest, LoadFileRequest, LoadUrlRequest, MuteRequest, NativeSnapshotResponse,
        PauseRequest, SeekRequest, UpdateMetadataRequest, VolumeRequest,
    },
};

const DESKTOP_UNSUPPORTED_ERR: &str =
    "Native mobile audio plugin is only available on Android and iOS";

pub fn init<R: Runtime, C: DeserializeOwned>(
    _app: &AppHandle<R>,
    _api: PluginApi<R, C>,
) -> Result<KokisAudio<R>, Box<dyn std::error::Error>> {
    Ok(KokisAudio(PhantomData))
}

/// Desktop placeholder handle; desktop builds continue using libmpv directly.
pub struct KokisAudio<R: Runtime>(PhantomData<fn() -> R>);

impl<R: Runtime> Clone for KokisAudio<R> {
    fn clone(&self) -> Self {
        Self(PhantomData)
    }
}

impl<R: Runtime> KokisAudio<R> {
    pub fn register_remote_action_listener(&self, _app: AppHandle<R>) -> Result<(), String> {
        Ok(())
    }

    pub fn load_url(&self, _req: LoadUrlRequest) -> Result<(), String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }

    pub fn load_file(&self, _req: LoadFileRequest) -> Result<(), String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }

    pub fn update_metadata(&self, _req: UpdateMetadataRequest) -> Result<(), String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }

    pub fn stop(&self) -> Result<(), String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }

    pub fn pause(&self, _req: PauseRequest) -> Result<(), String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }

    pub fn seek(&self, _req: SeekRequest) -> Result<(), String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }

    pub fn set_volume(&self, _req: VolumeRequest) -> Result<(), String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }

    pub fn set_mute(&self, _req: MuteRequest) -> Result<(), String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }

    pub fn apply_fx(&self, _req: ApplyFxRequest) -> Result<(), String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }

    pub fn get_snapshot(&self) -> Result<NativeSnapshotResponse, String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }
}

impl<R: Runtime> NativeAudioBridge for KokisAudio<R> {
    fn load_url(&self, req: LoadUrlRequest) -> Result<(), String> {
        KokisAudio::load_url(self, req)
    }

    fn load_file(&self, req: LoadFileRequest) -> Result<(), String> {
        KokisAudio::load_file(self, req)
    }

    fn update_metadata(&self, req: UpdateMetadataRequest) -> Result<(), String> {
        KokisAudio::update_metadata(self, req)
    }

    fn stop(&self) -> Result<(), String> {
        KokisAudio::stop(self)
    }

    fn pause(&self, req: PauseRequest) -> Result<(), String> {
        KokisAudio::pause(self, req)
    }

    fn seek(&self, req: SeekRequest) -> Result<(), String> {
        KokisAudio::seek(self, req)
    }

    fn set_volume(&self, req: VolumeRequest) -> Result<(), String> {
        KokisAudio::set_volume(self, req)
    }

    fn set_mute(&self, req: MuteRequest) -> Result<(), String> {
        KokisAudio::set_mute(self, req)
    }

    fn apply_fx(&self, req: ApplyFxRequest) -> Result<(), String> {
        KokisAudio::apply_fx(self, req)
    }

    fn get_snapshot(&self) -> Result<NativeSnapshotResponse, String> {
        KokisAudio::get_snapshot(self)
    }
}
