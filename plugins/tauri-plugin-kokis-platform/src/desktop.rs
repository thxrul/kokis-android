use serde::de::DeserializeOwned;
use std::marker::PhantomData;
use tauri::{plugin::PluginApi, AppHandle, Runtime};

use crate::{
    models::{
        sanitize_automotive_sections, validate_glass_request, validate_haptic_style,
        validate_share_request, AutomotiveSection, LiquidGlassRequest, LiquidGlassResponse,
        ShareTrackRequest, ShareTrackResponse, SystemAppearanceResponse,
    },
    NativePlatformBridge,
};

pub fn init<R: Runtime, C: DeserializeOwned>(
    _app: &AppHandle<R>,
    _api: PluginApi<R, C>,
) -> Result<KokisPlatform<R>, Box<dyn std::error::Error>> {
    Ok(KokisPlatform::default())
}

/// Safe desktop implementation for `tauri-plugin-kokis-platform`.
///
/// Validates request payloads with the same rules as mobile and returns clean, non-failing
/// desktop defaults so shared UI/Rust callers do not need platform-specific error handling.
pub struct KokisPlatform<R: Runtime>(PhantomData<fn() -> R>);

impl<R: Runtime> Default for KokisPlatform<R> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<R: Runtime> Clone for KokisPlatform<R> {
    fn clone(&self) -> Self {
        Self(PhantomData)
    }
}

impl<R: Runtime> KokisPlatform<R> {
    pub fn register_back_requested_listener(&self, _app: AppHandle<R>) -> Result<(), String> {
        Ok(())
    }

    pub fn register_appearance_changed_listener(&self, _app: AppHandle<R>) -> Result<(), String> {
        Ok(())
    }

    pub fn register_automotive_play_listener(&self, _app: AppHandle<R>) -> Result<(), String> {
        Ok(())
    }

    pub fn trigger_haptic(&self, style: &str) -> Result<(), String> {
        validate_haptic_style(style)
    }

    pub fn get_system_appearance(&self) -> Result<SystemAppearanceResponse, String> {
        Ok(SystemAppearanceResponse::desktop_default())
    }

    pub fn set_system_bar_style(&self, _dark_icons: bool) -> Result<(), String> {
        Ok(())
    }

    pub fn configure_liquid_glass(
        &self,
        req: LiquidGlassRequest,
    ) -> Result<LiquidGlassResponse, String> {
        validate_glass_request(&req)?;
        Ok(LiquidGlassResponse {
            applied: false,
            native_glass_available: false,
        })
    }

    pub fn set_can_go_back(&self, _can_go_back: bool) -> Result<(), String> {
        Ok(())
    }

    pub fn share_track(&self, req: ShareTrackRequest) -> Result<ShareTrackResponse, String> {
        validate_share_request(&req)?;
        Ok(ShareTrackResponse { shared: false })
    }

    pub fn sync_automotive_library(&self, sections: Vec<AutomotiveSection>) -> Result<(), String> {
        let _ = sanitize_automotive_sections(sections);
        Ok(())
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
