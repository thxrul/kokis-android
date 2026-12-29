use serde::{de::DeserializeOwned, Serialize};
use tauri::{
    ipc::{Channel, InvokeResponseBody},
    plugin::{PluginApi, PluginHandle},
    AppHandle, Emitter, Runtime,
};

use crate::{
    models::{
        sanitize_automotive_sections, validate_glass_request, validate_haptic_style,
        validate_share_request, AckResponse, AutomotivePlayEvent, AutomotiveSection,
        BackRequestedEvent, CanGoBackRequest, EmptyRequest, HapticRequest, LiquidGlassRequest,
        LiquidGlassResponse, ShareTrackRequest, ShareTrackResponse, SyncAutomotiveLibraryRequest,
        SystemAppearanceResponse, SystemBarStyleRequest,
    },
    NativePlatformBridge, APPEARANCE_CHANGED_EVENT, AUTOMOTIVE_PLAY_EVENT, BACK_REQUESTED_EVENT,
};

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_kokis_platform);

#[cfg(target_os = "android")]
const ANDROID_PLUGIN_IDENTIFIER: &str = "com.thxrul.kokis.platform";
#[cfg(target_os = "android")]
const ANDROID_PLUGIN_CLASS: &str = "KokisPlatformPlugin";

const NATIVE_BACK_REQUESTED_EVENT: &str = "back-requested";
const NATIVE_APPEARANCE_CHANGED_EVENT: &str = "system-appearance-changed";
const NATIVE_AUTOMOTIVE_PLAY_EVENT: &str = "automotive-play";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RegisterListenerRequest {
    event: &'static str,
    handler: Channel<serde_json::Value>,
}

pub fn init<R: Runtime, C: DeserializeOwned>(
    app: &AppHandle<R>,
    api: PluginApi<R, C>,
) -> Result<KokisPlatform<R>, Box<dyn std::error::Error>> {
    #[cfg(target_os = "android")]
    let handle = api.register_android_plugin(ANDROID_PLUGIN_IDENTIFIER, ANDROID_PLUGIN_CLASS)?;
    #[cfg(target_os = "ios")]
    let handle = api.register_ios_plugin(init_plugin_kokis_platform)?;

    let platform = KokisPlatform(handle);
    let _ = platform.register_back_requested_listener(app.clone());
    let _ = platform.register_appearance_changed_listener(app.clone());
    let _ = platform.register_automotive_play_listener(app.clone());
    Ok(platform)
}

/// Access handle to the native Android/iOS Kokis platform-UX & automotive plugin.
pub struct KokisPlatform<R: Runtime>(PluginHandle<R>);

impl<R: Runtime> Clone for KokisPlatform<R> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<R: Runtime> KokisPlatform<R> {
    fn invoke_ack<P: Serialize>(&self, command: &str, payload: P) -> Result<(), String> {
        let ack = self
            .0
            .run_mobile_plugin::<Option<AckResponse>>(command, payload)
            .map_err(|err| format!("Native platform command `{command}` failed: {err}"))?;
        if let Some(AckResponse { ok: false }) = ack {
            return Err(format!(
                "Native platform command `{command}` returned ok=false"
            ));
        }
        Ok(())
    }

    /// Registers a Tauri mobile plugin channel listener for native `trigger("back-requested", ...)`
    /// events and emits `kokis-platform://back-requested` with `()` to the app/WebView.
    pub fn register_back_requested_listener(&self, app: AppHandle<R>) -> Result<(), String> {
        let handler = Channel::<serde_json::Value>::new(move |body| {
            if let InvokeResponseBody::Json(json) = body {
                if let Ok(event) = serde_json::from_str::<BackRequestedEvent>(&json) {
                    if event.triggered {
                        let _ = app.emit(BACK_REQUESTED_EVENT, ());
                    }
                }
            }
            Ok(())
        });
        self.invoke_ack(
            "registerListener",
            RegisterListenerRequest {
                event: NATIVE_BACK_REQUESTED_EVENT,
                handler,
            },
        )
    }

    /// Registers a Tauri mobile plugin channel listener for native
    /// `trigger("system-appearance-changed", ...)` events, sanitizes hex/scale fields, and emits
    /// `kokis-platform://appearance-changed` to the app/WebView.
    pub fn register_appearance_changed_listener(&self, app: AppHandle<R>) -> Result<(), String> {
        let handler = Channel::<serde_json::Value>::new(move |body| {
            if let InvokeResponseBody::Json(json) = body {
                if let Ok(appearance) = serde_json::from_str::<SystemAppearanceResponse>(&json) {
                    let _ = app.emit(APPEARANCE_CHANGED_EVENT, appearance.sanitized());
                }
            }
            Ok(())
        });
        self.invoke_ack(
            "registerListener",
            RegisterListenerRequest {
                event: NATIVE_APPEARANCE_CHANGED_EVENT,
                handler,
            },
        )
    }

    /// Registers a Tauri mobile plugin channel listener for native `trigger("automotive-play", ...)`
    /// events, validates `id` and `kind`, and emits `kokis-platform://automotive-play`.
    pub fn register_automotive_play_listener(&self, app: AppHandle<R>) -> Result<(), String> {
        let handler = Channel::<serde_json::Value>::new(move |body| {
            if let InvokeResponseBody::Json(json) = body {
                if let Ok(event) = serde_json::from_str::<AutomotivePlayEvent>(&json) {
                    if event.is_valid() {
                        let _ = app.emit(AUTOMOTIVE_PLAY_EVENT, event);
                    }
                }
            }
            Ok(())
        });
        self.invoke_ack(
            "registerListener",
            RegisterListenerRequest {
                event: NATIVE_AUTOMOTIVE_PLAY_EVENT,
                handler,
            },
        )
    }

    pub fn trigger_haptic(&self, style: &str) -> Result<(), String> {
        validate_haptic_style(style)?;
        self.invoke_ack(
            "triggerHaptic",
            HapticRequest {
                style: style.to_owned(),
            },
        )
    }

    pub fn get_system_appearance(&self) -> Result<SystemAppearanceResponse, String> {
        let resp: SystemAppearanceResponse = self
            .0
            .run_mobile_plugin("getSystemAppearance", EmptyRequest {})
            .map_err(|err| format!("Native platform command `getSystemAppearance` failed: {err}"))?;
        Ok(resp.sanitized())
    }

    pub fn set_system_bar_style(&self, dark_icons: bool) -> Result<(), String> {
        self.invoke_ack("setSystemBarStyle", SystemBarStyleRequest { dark_icons })
    }

    pub fn configure_liquid_glass(
        &self,
        req: LiquidGlassRequest,
    ) -> Result<LiquidGlassResponse, String> {
        validate_glass_request(&req)?;
        self.0
            .run_mobile_plugin("configureLiquidGlass", req)
            .map_err(|err| format!("Native platform command `configureLiquidGlass` failed: {err}"))
    }

    pub fn set_can_go_back(&self, can_go_back: bool) -> Result<(), String> {
        self.invoke_ack("setCanGoBack", CanGoBackRequest { can_go_back })
    }

    pub fn share_track(&self, req: ShareTrackRequest) -> Result<ShareTrackResponse, String> {
        validate_share_request(&req)?;
        self.0
            .run_mobile_plugin("shareTrack", req)
            .map_err(|err| format!("Native platform command `shareTrack` failed: {err}"))
    }

    pub fn sync_automotive_library(&self, sections: Vec<AutomotiveSection>) -> Result<(), String> {
        let sanitized = sanitize_automotive_sections(sections);
        self.invoke_ack(
            "syncAutomotiveLibrary",
            SyncAutomotiveLibraryRequest {
                sections: sanitized,
            },
        )
    }
}

impl<R: Runtime> NativePlatformBridge for KokisPlatform<R> {
    fn trigger_haptic(&self, style: &str) -> Result<(), String> {
        KokisPlatform::trigger_haptic(self, style)
    }

    fn get_system_appearance(&self) -> Result<SystemAppearanceResponse, String> {
        KokisPlatform::get_system_appearance(self)
    }

    fn set_system_bar_style(&self, dark_icons: bool) -> Result<(), String> {
        KokisPlatform::set_system_bar_style(self, dark_icons)
    }

    fn configure_liquid_glass(
        &self,
        req: LiquidGlassRequest,
    ) -> Result<LiquidGlassResponse, String> {
        KokisPlatform::configure_liquid_glass(self, req)
    }

    fn set_can_go_back(&self, can_go_back: bool) -> Result<(), String> {
        KokisPlatform::set_can_go_back(self, can_go_back)
    }

    fn share_track(&self, req: ShareTrackRequest) -> Result<ShareTrackResponse, String> {
        KokisPlatform::share_track(self, req)
    }

    fn sync_automotive_library(&self, sections: Vec<AutomotiveSection>) -> Result<(), String> {
        KokisPlatform::sync_automotive_library(self, sections)
    }
}
