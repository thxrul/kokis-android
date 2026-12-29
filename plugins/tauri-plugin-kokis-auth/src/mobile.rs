use serde::{de::DeserializeOwned, Serialize};
use tauri::{
    ipc::{Channel, InvokeResponseBody},
    plugin::{PluginApi, PluginHandle},
    AppHandle, Emitter, Runtime,
};
use zeroize::Zeroizing;

use crate::{
    models::{
        validate_export_name, validate_login_start_url, validate_secret_key, validate_secret_value,
        AckResponse, BeginLoginRequest, CloseLoginRequest, EmptyRequest, ExportFileRequest,
        ExportFileResponse, ExtractedCookiesResponse, LoginReadyEvent, SecretKeyRequest,
        SecretReadResponse, SecretWriteRequest,
    },
    store::NativeAuthBridge,
    MUSIC_LOGIN_READY_EVENT,
};

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_kokis_auth);

const ANDROID_PLUGIN_IDENTIFIER: &str = "com.thxrul.kokis.auth";
const ANDROID_PLUGIN_CLASS: &str = "KokisAuthPlugin";
const NATIVE_LOGIN_READY_EVENT: &str = "login-ready";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RegisterListenerRequest {
    event: &'static str,
    handler: Channel<serde_json::Value>,
}

pub fn init<R: Runtime, C: DeserializeOwned>(
    app: &AppHandle<R>,
    api: PluginApi<R, C>,
) -> Result<KokisAuth<R>, Box<dyn std::error::Error>> {
    #[cfg(target_os = "android")]
    let handle = api.register_android_plugin(ANDROID_PLUGIN_IDENTIFIER, ANDROID_PLUGIN_CLASS)?;
    #[cfg(target_os = "ios")]
    let handle = api.register_ios_plugin(init_plugin_kokis_auth)?;

    let auth = KokisAuth(handle);
    let _ = auth.register_login_ready_listener(app.clone());
    Ok(auth)
}

/// Access handle to the native Android/iOS Kokis auth, secure-storage, and file-export plugin.
pub struct KokisAuth<R: Runtime>(PluginHandle<R>);

impl<R: Runtime> Clone for KokisAuth<R> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<R: Runtime> KokisAuth<R> {
    fn invoke_ack<P: Serialize>(&self, command: &str, payload: P) -> Result<(), String> {
        let ack = self
            .0
            .run_mobile_plugin::<Option<AckResponse>>(command, payload)
            .map_err(|err| format!("Native auth command `{command}` failed: {err}"))?;
        if let Some(AckResponse { ok: false }) = ack {
            return Err(format!("Native auth command `{command}` returned ok=false"));
        }
        Ok(())
    }

    /// Registers a Tauri mobile plugin channel listener for native `trigger("login-ready", ...)`
    /// events and emits `music-login-ready` with an empty `()` payload to the WebView.
    /// Zero cookies or credentials are ever sent to JS.
    pub fn register_login_ready_listener(&self, app: AppHandle<R>) -> Result<(), String> {
        let handler = Channel::<serde_json::Value>::new(move |body| {
            if let InvokeResponseBody::Json(json) = body {
                if let Ok(event) = serde_json::from_str::<LoginReadyEvent>(&json) {
                    if event.ready {
                        let _ = app.emit(MUSIC_LOGIN_READY_EVENT, ());
                    }
                }
            }
            Ok(())
        });
        self.invoke_ack(
            "registerListener",
            RegisterListenerRequest {
                event: NATIVE_LOGIN_READY_EVENT,
                handler,
            },
        )
    }

    pub fn secret_read(&self, key: &str) -> Result<Option<String>, String> {
        validate_secret_key(key)?;
        let resp: SecretReadResponse = self
            .0
            .run_mobile_plugin(
                "secretRead",
                SecretKeyRequest {
                    key: key.to_owned(),
                },
            )
            .map_err(|err| format!("Native auth command `secretRead` failed: {err}"))?;
        Ok(resp.value)
    }

    pub fn secret_write(&self, key: &str, value: &str) -> Result<(), String> {
        validate_secret_key(key)?;
        validate_secret_value(value)?;
        let req = Zeroizing::new(SecretWriteRequest {
            key: key.to_owned(),
            value: value.to_owned(),
        });
        self.invoke_ack("secretWrite", &*req)
    }

    pub fn secret_delete(&self, key: &str) -> Result<(), String> {
        validate_secret_key(key)?;
        self.invoke_ack(
            "secretDelete",
            SecretKeyRequest {
                key: key.to_owned(),
            },
        )
    }

    pub fn begin_login(&self, url: &str) -> Result<(), String> {
        validate_login_start_url(url)?;
        self.invoke_ack(
            "beginLogin",
            BeginLoginRequest {
                url: url.to_owned(),
            },
        )
    }

    pub fn extract_login_cookies(&self) -> Result<ExtractedCookiesResponse, String> {
        self.0
            .run_mobile_plugin("extractLoginCookies", EmptyRequest {})
            .map_err(|err| format!("Native auth command `extractLoginCookies` failed: {err}"))
    }

    pub fn close_login(&self, clear_cookies: bool) -> Result<(), String> {
        self.invoke_ack("closeLogin", CloseLoginRequest { clear_cookies })
    }

    pub fn clear_login_data(&self) -> Result<(), String> {
        self.invoke_ack("clearLoginData", EmptyRequest {})
    }

    pub fn export_file(&self, req: ExportFileRequest) -> Result<ExportFileResponse, String> {
        if req.source_path.is_empty() || req.source_path.as_bytes().contains(&0) {
            return Err("Export source path is invalid".into());
        }
        validate_export_name(&req.suggested_name)?;
        if req.mime_type.is_empty() || req.mime_type.bytes().any(|b| b.is_ascii_control()) {
            return Err("Export MIME type is invalid".into());
        }
        self.0
            .run_mobile_plugin("exportFile", req)
            .map_err(|err| format!("Native auth command `exportFile` failed: {err}"))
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
