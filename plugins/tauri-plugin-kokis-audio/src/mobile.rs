use serde::{de::DeserializeOwned, Serialize};
use tauri::{
    ipc::{Channel, InvokeResponseBody},
    plugin::{PluginApi, PluginHandle},
    AppHandle, Emitter, Runtime,
};

use crate::{
    engine::NativeAudioBridge,
    models::{
        AckResponse, ApplyFxRequest, EmptyRequest, LoadFileRequest, LoadUrlRequest, MuteRequest,
        NativeSnapshotResponse, PauseRequest, RemoteActionEvent, SeekRequest,
        UpdateMetadataRequest, VolumeRequest,
    },
    REMOTE_ACTION_EVENT,
};

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_kokis_audio);

const ANDROID_PLUGIN_IDENTIFIER: &str = "com.thxrul.kokis.audio";
const ANDROID_PLUGIN_CLASS: &str = "KokisAudioPlugin";
const NATIVE_REMOTE_ACTION_EVENT: &str = "remote-action";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RegisterListenerRequest {
    event: &'static str,
    handler: Channel<serde_json::Value>,
}

pub fn init<R: Runtime, C: DeserializeOwned>(
    app: &AppHandle<R>,
    api: PluginApi<R, C>,
) -> Result<KokisAudio<R>, Box<dyn std::error::Error>> {
    #[cfg(target_os = "android")]
    let handle = api.register_android_plugin(ANDROID_PLUGIN_IDENTIFIER, ANDROID_PLUGIN_CLASS)?;
    #[cfg(target_os = "ios")]
    let handle = api.register_ios_plugin(init_plugin_kokis_audio)?;

    let audio = KokisAudio(handle);
    let _ = audio.register_remote_action_listener(app.clone());
    Ok(audio)
}

/// Access handle to the native Android/iOS Kokis audio plugin.
pub struct KokisAudio<R: Runtime>(PluginHandle<R>);

impl<R: Runtime> Clone for KokisAudio<R> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<R: Runtime> KokisAudio<R> {
    fn invoke_ack<P: Serialize>(&self, command: &str, payload: P) -> Result<(), String> {
        let ack = self
            .0
            .run_mobile_plugin::<Option<AckResponse>>(command, payload)
            .map_err(|err| format!("Native audio command `{command}` failed: {err}"))?;
        if let Some(AckResponse { ok: false }) = ack {
            return Err(format!("Native audio command `{command}` returned ok=false"));
        }
        Ok(())
    }

    /// Registers a Tauri mobile plugin channel listener for native `trigger("remote-action", ...)`
    /// events and re-emits validated events to the app/WebView as `kokis-audio://remote-action`.
    pub fn register_remote_action_listener(&self, app: AppHandle<R>) -> Result<(), String> {
        let handler = Channel::<serde_json::Value>::new(move |body| {
            if let InvokeResponseBody::Json(json) = body {
                if let Ok(event) = serde_json::from_str::<RemoteActionEvent>(&json) {
                    if event.is_valid() {
                        let _ = app.emit(REMOTE_ACTION_EVENT, event);
                    }
                }
            }
            Ok(())
        });
        self.invoke_ack(
            "registerListener",
            RegisterListenerRequest {
                event: NATIVE_REMOTE_ACTION_EVENT,
                handler,
            },
        )
    }

    pub fn load_url(&self, req: LoadUrlRequest) -> Result<(), String> {
        self.invoke_ack("loadUrl", req)
    }

    pub fn load_file(&self, req: LoadFileRequest) -> Result<(), String> {
        self.invoke_ack("loadFile", req)
    }

    pub fn update_metadata(&self, req: UpdateMetadataRequest) -> Result<(), String> {
        self.invoke_ack("updateMetadata", req)
    }

    pub fn stop(&self) -> Result<(), String> {
        self.invoke_ack("stop", EmptyRequest {})
    }

    pub fn pause(&self, req: PauseRequest) -> Result<(), String> {
        self.invoke_ack("pause", req)
    }

    pub fn seek(&self, req: SeekRequest) -> Result<(), String> {
        self.invoke_ack("seek", req)
    }

    pub fn set_volume(&self, req: VolumeRequest) -> Result<(), String> {
        self.invoke_ack("setVolume", req)
    }

    pub fn set_mute(&self, req: MuteRequest) -> Result<(), String> {
        self.invoke_ack("setMute", req)
    }

    pub fn apply_fx(&self, req: ApplyFxRequest) -> Result<(), String> {
        self.invoke_ack("applyFx", req)
    }

    pub fn get_snapshot(&self) -> Result<NativeSnapshotResponse, String> {
        self.0
            .run_mobile_plugin("getSnapshot", EmptyRequest {})
            .map_err(|err| format!("Native audio command `getSnapshot` failed: {err}"))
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
