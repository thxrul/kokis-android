use kyuutube_youtube_account::SecretStore;
use std::sync::Arc;
use zeroize::Zeroizing;

use crate::models::{
    validate_secret_key, validate_secret_value, ExportFileRequest, ExportFileResponse,
    ExtractedCookiesResponse,
};

/// Bridge abstraction over the native Android/iOS auth, secure storage, login
/// sheet, and file-export plugin commands.
///
/// Implemented by [`crate::KokisAuth`] and mockable in desktop unit tests.
pub trait NativeAuthBridge: Send + Sync {
    fn secret_read(&self, key: &str) -> Result<Option<String>, String>;
    fn secret_write(&self, key: &str, value: &str) -> Result<(), String>;
    fn secret_delete(&self, key: &str) -> Result<(), String>;
    fn begin_login(&self, url: &str) -> Result<(), String>;
    fn extract_login_cookies(&self) -> Result<ExtractedCookiesResponse, String>;
    fn close_login(&self, clear_cookies: bool) -> Result<(), String>;
    fn clear_login_data(&self) -> Result<(), String>;
    fn export_file(&self, req: ExportFileRequest) -> Result<ExportFileResponse, String>;
}

impl<T: NativeAuthBridge + ?Sized> NativeAuthBridge for Arc<T> {
    fn secret_read(&self, key: &str) -> Result<Option<String>, String> {
        (**self).secret_read(key)
    }

    fn secret_write(&self, key: &str, value: &str) -> Result<(), String> {
        (**self).secret_write(key, value)
    }

    fn secret_delete(&self, key: &str) -> Result<(), String> {
        (**self).secret_delete(key)
    }

    fn begin_login(&self, url: &str) -> Result<(), String> {
        (**self).begin_login(url)
    }

    fn extract_login_cookies(&self) -> Result<ExtractedCookiesResponse, String> {
        (**self).extract_login_cookies()
    }

    fn close_login(&self, clear_cookies: bool) -> Result<(), String> {
        (**self).close_login(clear_cookies)
    }

    fn clear_login_data(&self) -> Result<(), String> {
        (**self).clear_login_data()
    }

    fn export_file(&self, req: ExportFileRequest) -> Result<ExportFileResponse, String> {
        (**self).export_file(req)
    }
}

/// [`kyuutube_youtube_account::SecretStore`] implementation backed by the native
/// Android Keystore / iOS Keychain bridge.
pub struct MobileSecretStore<B: NativeAuthBridge> {
    bridge: B,
}

impl<B: NativeAuthBridge> MobileSecretStore<B> {
    pub fn new(bridge: B) -> Self {
        Self { bridge }
    }

    pub fn bridge(&self) -> &B {
        &self.bridge
    }
}

impl<B: NativeAuthBridge + Clone> Clone for MobileSecretStore<B> {
    fn clone(&self) -> Self {
        Self {
            bridge: self.bridge.clone(),
        }
    }
}

impl<B: NativeAuthBridge> SecretStore for MobileSecretStore<B> {
    fn read(&self, name: &str) -> Result<Option<Zeroizing<String>>, String> {
        validate_secret_key(name)?;
        Ok(self.bridge.secret_read(name)?.map(Zeroizing::new))
    }

    fn write(&self, name: &str, value: &str) -> Result<(), String> {
        validate_secret_key(name)?;
        validate_secret_value(value)?;
        self.bridge.secret_write(name, value)
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        validate_secret_key(name)?;
        self.bridge.secret_delete(name)
    }
}
