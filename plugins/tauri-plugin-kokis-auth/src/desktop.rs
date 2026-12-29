use serde::de::DeserializeOwned;
use std::marker::PhantomData;
use tauri::{plugin::PluginApi, AppHandle, Runtime};

use crate::{
    models::{ExportFileRequest, ExportFileResponse, ExtractedCookiesResponse},
    store::NativeAuthBridge,
};

const DESKTOP_UNSUPPORTED_ERR: &str =
    "Native mobile auth plugin is only available on Android and iOS";

pub fn init<R: Runtime, C: DeserializeOwned>(
    _app: &AppHandle<R>,
    _api: PluginApi<R, C>,
) -> Result<KokisAuth<R>, Box<dyn std::error::Error>> {
    Ok(KokisAuth(PhantomData))
}

/// Desktop placeholder handle; desktop builds continue using OS keyring and WebView login windows.
pub struct KokisAuth<R: Runtime>(PhantomData<fn() -> R>);

impl<R: Runtime> Clone for KokisAuth<R> {
    fn clone(&self) -> Self {
        Self(PhantomData)
    }
}

impl<R: Runtime> KokisAuth<R> {
    pub fn register_login_ready_listener(&self, _app: AppHandle<R>) -> Result<(), String> {
        Ok(())
    }

    pub fn secret_read(&self, _key: &str) -> Result<Option<String>, String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }

    pub fn secret_write(&self, _key: &str, _value: &str) -> Result<(), String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }

    pub fn secret_delete(&self, _key: &str) -> Result<(), String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }

    pub fn begin_login(&self, _url: &str) -> Result<(), String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }

    pub fn extract_login_cookies(&self) -> Result<ExtractedCookiesResponse, String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }

    pub fn close_login(&self, _clear_cookies: bool) -> Result<(), String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }

    pub fn clear_login_data(&self) -> Result<(), String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }

    pub fn export_file(&self, _req: ExportFileRequest) -> Result<ExportFileResponse, String> {
        Err(DESKTOP_UNSUPPORTED_ERR.into())
    }
}

impl<R: Runtime> NativeAuthBridge for KokisAuth<R> {
    fn secret_read(&self, key: &str) -> Result<Option<String>, String> {
        KokisAuth::secret_read(self, key)
    }

    fn secret_write(&self, key: &str, value: &str) -> Result<(), String> {
        KokisAuth::secret_write(self, key, value)
    }

    fn secret_delete(&self, key: &str) -> Result<(), String> {
        KokisAuth::secret_delete(self, key)
    }

    fn begin_login(&self, url: &str) -> Result<(), String> {
        KokisAuth::begin_login(self, url)
    }

    fn extract_login_cookies(&self) -> Result<ExtractedCookiesResponse, String> {
        KokisAuth::extract_login_cookies(self)
    }

    fn close_login(&self, clear_cookies: bool) -> Result<(), String> {
        KokisAuth::close_login(self, clear_cookies)
    }

    fn clear_login_data(&self) -> Result<(), String> {
        KokisAuth::clear_login_data(self)
    }

    fn export_file(&self, req: ExportFileRequest) -> Result<ExportFileResponse, String> {
        KokisAuth::export_file(self, req)
    }
}
