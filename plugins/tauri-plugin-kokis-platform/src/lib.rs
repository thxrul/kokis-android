pub mod models;

#[cfg(desktop)]
mod desktop;
#[cfg(mobile)]
mod mobile;

#[cfg(desktop)]
pub use desktop::KokisPlatform;
#[cfg(mobile)]
pub use mobile::KokisPlatform;

pub use models::{
    clamp_dynamic_type_scale, is_allowed_artwork_url, is_valid_automotive_id,
    sanitize_automotive_sections, validate_glass_request, validate_haptic_style,
    validate_hex_color, validate_share_request, validate_share_url, AckResponse, AutomotiveItem,
    AutomotivePlayEvent, AutomotiveSection, BackRequestedEvent, CanGoBackRequest, EmptyRequest,
    HapticRequest, LiquidGlassRequest, LiquidGlassResponse, ShareTrackRequest, ShareTrackResponse,
    SyncAutomotiveLibraryRequest, SystemAppearanceResponse, SystemBarStyleRequest,
    ALLOWED_ARTWORK_HOSTS, ALLOWED_SHARE_HOSTS, MAX_ARTWORK_URL_BYTES, MAX_AUTOMOTIVE_ID_LEN,
    MAX_AUTOMOTIVE_ITEMS_PER_SECTION, MAX_AUTOMOTIVE_SECTIONS, MAX_AUTOMOTIVE_TEXT_CHARS,
    MAX_DYNAMIC_TYPE_SCALE, MAX_GLASS_BOTTOM_INSET_PX, MAX_SHARE_TEXT_BYTES, MAX_SHARE_URL_BYTES,
    MIN_DYNAMIC_TYPE_SCALE, VALID_AUTOMOTIVE_KINDS, VALID_GLASS_STYLES, VALID_HAPTIC_STYLES,
};

use std::sync::Arc;
use tauri::{
    plugin::{Builder, TauriPlugin},
    Manager, Runtime,
};

pub const PLUGIN_NAME: &str = "kokis-platform";
pub const BACK_REQUESTED_EVENT: &str = "kokis-platform://back-requested";
pub const APPEARANCE_CHANGED_EVENT: &str = "kokis-platform://appearance-changed";
pub const AUTOMOTIVE_PLAY_EVENT: &str = "kokis-platform://automotive-play";

/// Bridge abstraction over the native Android/iOS platform-UX & automotive plugin commands.
///
/// Implemented by [`KokisPlatform`] and mockable in desktop unit tests.
pub trait NativePlatformBridge: Send + Sync {
    fn trigger_haptic(&self, style: &str) -> Result<(), String>;
    fn get_system_appearance(&self) -> Result<SystemAppearanceResponse, String>;
    fn set_system_bar_style(&self, dark_icons: bool) -> Result<(), String>;
    fn configure_liquid_glass(
        &self,
        req: LiquidGlassRequest,
    ) -> Result<LiquidGlassResponse, String>;
    fn set_can_go_back(&self, can_go_back: bool) -> Result<(), String>;
    fn share_track(&self, req: ShareTrackRequest) -> Result<ShareTrackResponse, String>;
    fn sync_automotive_library(&self, sections: Vec<AutomotiveSection>) -> Result<(), String>;
}

impl<T: NativePlatformBridge + ?Sized> NativePlatformBridge for Arc<T> {
    fn trigger_haptic(&self, style: &str) -> Result<(), String> {
        (**self).trigger_haptic(style)
    }

    fn get_system_appearance(&self) -> Result<SystemAppearanceResponse, String> {
        (**self).get_system_appearance()
    }

    fn set_system_bar_style(&self, dark_icons: bool) -> Result<(), String> {
        (**self).set_system_bar_style(dark_icons)
    }

    fn configure_liquid_glass(
        &self,
        req: LiquidGlassRequest,
    ) -> Result<LiquidGlassResponse, String> {
        (**self).configure_liquid_glass(req)
    }

    fn set_can_go_back(&self, can_go_back: bool) -> Result<(), String> {
        (**self).set_can_go_back(can_go_back)
    }

    fn share_track(&self, req: ShareTrackRequest) -> Result<ShareTrackResponse, String> {
        (**self).share_track(req)
    }

    fn sync_automotive_library(&self, sections: Vec<AutomotiveSection>) -> Result<(), String> {
        (**self).sync_automotive_library(sections)
    }
}

/// Extension trait providing access to the Kokis native mobile platform plugin handle.
pub trait KokisPlatformExt<R: Runtime> {
    fn kokis_platform(&self) -> &KokisPlatform<R>;
}

impl<R: Runtime, T: Manager<R>> KokisPlatformExt<R> for T {
    fn kokis_platform(&self) -> &KokisPlatform<R> {
        self.state::<KokisPlatform<R>>().inner()
    }
}

/// Initializes the `kokis-platform` Tauri v2 plugin.
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new(PLUGIN_NAME)
        .setup(|app, api| {
            #[cfg(mobile)]
            let platform = mobile::init(app, api)?;
            #[cfg(desktop)]
            let platform = desktop::init(app, api)?;
            app.manage(platform);
            Ok(())
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct MockPlatformState {
        haptics: Vec<String>,
        system_bars: Vec<bool>,
        glass_requests: Vec<LiquidGlassRequest>,
        can_go_back_calls: Vec<bool>,
        share_requests: Vec<ShareTrackRequest>,
        automotive_syncs: Vec<Vec<AutomotiveSection>>,
        appearance: SystemAppearanceResponse,
        glass_response: LiquidGlassResponse,
        share_shared: bool,
    }

    struct MockPlatformBridge {
        state: Mutex<MockPlatformState>,
    }

    impl MockPlatformBridge {
        fn new() -> Self {
            Self {
                state: Mutex::new(MockPlatformState {
                    appearance: SystemAppearanceResponse {
                        material_you_seed_hex: Some("#6750a4".into()),
                        material_you_primary_hex: Some("#6750a4".into()),
                        material_you_secondary_hex: Some("#625b71".into()),
                        material_you_tertiary_hex: Some("#7d5260".into()),
                        dynamic_type_scale: 1.15,
                        reduced_transparency: false,
                        reduced_motion: false,
                        native_glass_available: true,
                        dark_mode: true,
                    },
                    glass_response: LiquidGlassResponse {
                        applied: true,
                        native_glass_available: true,
                    },
                    share_shared: true,
                    ..Default::default()
                }),
            }
        }
    }

    impl NativePlatformBridge for MockPlatformBridge {
        fn trigger_haptic(&self, style: &str) -> Result<(), String> {
            validate_haptic_style(style)?;
            self.state.lock().unwrap().haptics.push(style.to_owned());
            Ok(())
        }

        fn get_system_appearance(&self) -> Result<SystemAppearanceResponse, String> {
            Ok(self.state.lock().unwrap().appearance.clone().sanitized())
        }

        fn set_system_bar_style(&self, dark_icons: bool) -> Result<(), String> {
            self.state.lock().unwrap().system_bars.push(dark_icons);
            Ok(())
        }

        fn configure_liquid_glass(
            &self,
            req: LiquidGlassRequest,
        ) -> Result<LiquidGlassResponse, String> {
            validate_glass_request(&req)?;
            let mut guard = self.state.lock().unwrap();
            guard.glass_requests.push(req);
            Ok(guard.glass_response.clone())
        }

        fn set_can_go_back(&self, can_go_back: bool) -> Result<(), String> {
            self.state
                .lock()
                .unwrap()
                .can_go_back_calls
                .push(can_go_back);
            Ok(())
        }

        fn share_track(&self, req: ShareTrackRequest) -> Result<ShareTrackResponse, String> {
            validate_share_request(&req)?;
            let mut guard = self.state.lock().unwrap();
            guard.share_requests.push(req);
            Ok(ShareTrackResponse {
                shared: guard.share_shared,
            })
        }

        fn sync_automotive_library(&self, sections: Vec<AutomotiveSection>) -> Result<(), String> {
            let clean = sanitize_automotive_sections(sections);
            self.state.lock().unwrap().automotive_syncs.push(clean);
            Ok(())
        }
    }

    #[test]
    fn json_models_use_exact_camel_case_schema() {
        // 1. HapticRequest
        let haptic = HapticRequest {
            style: "selection".into(),
        };
        let haptic_json = serde_json::to_value(&haptic).unwrap();
        assert_eq!(haptic_json["style"], "selection");
        assert_eq!(
            serde_json::from_value::<HapticRequest>(haptic_json).unwrap(),
            haptic
        );

        // 2. SystemAppearanceResponse
        let appearance = SystemAppearanceResponse {
            material_you_seed_hex: Some("#6750a4".into()),
            material_you_primary_hex: Some("#6750a4".into()),
            material_you_secondary_hex: Some("#625b71".into()),
            material_you_tertiary_hex: Some("#7d5260".into()),
            dynamic_type_scale: 1.25,
            reduced_transparency: true,
            reduced_motion: false,
            native_glass_available: true,
            dark_mode: true,
        };
        let appearance_json = serde_json::to_value(&appearance).unwrap();
        assert_eq!(appearance_json["materialYouSeedHex"], "#6750a4");
        assert_eq!(appearance_json["materialYouPrimaryHex"], "#6750a4");
        assert_eq!(appearance_json["materialYouSecondaryHex"], "#625b71");
        assert_eq!(appearance_json["materialYouTertiaryHex"], "#7d5260");
        assert_eq!(appearance_json["dynamicTypeScale"], 1.25);
        assert_eq!(appearance_json["reducedTransparency"], true);
        assert_eq!(appearance_json["reducedMotion"], false);
        assert_eq!(appearance_json["nativeGlassAvailable"], true);
        assert_eq!(appearance_json["darkMode"], true);
        assert_eq!(
            serde_json::from_value::<SystemAppearanceResponse>(appearance_json).unwrap(),
            appearance
        );
        let empty_appearance: SystemAppearanceResponse = serde_json::from_str("{}").unwrap();
        assert_eq!(empty_appearance.dynamic_type_scale, 1.0);
        assert!(empty_appearance.material_you_seed_hex.is_none());
        assert!(!empty_appearance.reduced_transparency);

        // 3. SystemBarStyleRequest
        let bars = SystemBarStyleRequest { dark_icons: true };
        let bars_json = serde_json::to_value(&bars).unwrap();
        assert_eq!(bars_json["darkIcons"], true);
        assert_eq!(
            serde_json::from_value::<SystemBarStyleRequest>(bars_json).unwrap(),
            bars
        );

        // 4. LiquidGlassRequest
        let glass_req = LiquidGlassRequest {
            enabled: true,
            style: "regular".into(),
            bottom_inset_px: 144.0,
        };
        let glass_req_json = serde_json::to_value(&glass_req).unwrap();
        assert_eq!(glass_req_json["enabled"], true);
        assert_eq!(glass_req_json["style"], "regular");
        assert_eq!(glass_req_json["bottomInsetPx"], 144.0);
        assert_eq!(
            serde_json::from_value::<LiquidGlassRequest>(glass_req_json).unwrap(),
            glass_req
        );

        // 5. LiquidGlassResponse
        let glass_resp = LiquidGlassResponse {
            applied: true,
            native_glass_available: true,
        };
        let glass_resp_json = serde_json::to_value(&glass_resp).unwrap();
        assert_eq!(glass_resp_json["applied"], true);
        assert_eq!(glass_resp_json["nativeGlassAvailable"], true);
        assert_eq!(
            serde_json::from_value::<LiquidGlassResponse>(glass_resp_json).unwrap(),
            glass_resp
        );
        assert_eq!(
            serde_json::from_str::<LiquidGlassResponse>("{}").unwrap(),
            LiquidGlassResponse {
                applied: false,
                native_glass_available: false,
            }
        );

        // 6. CanGoBackRequest
        let back_req = CanGoBackRequest { can_go_back: true };
        let back_req_json = serde_json::to_value(&back_req).unwrap();
        assert_eq!(back_req_json["canGoBack"], true);
        assert_eq!(
            serde_json::from_value::<CanGoBackRequest>(back_req_json).unwrap(),
            back_req
        );

        // 7. ShareTrackRequest
        let share_req = ShareTrackRequest {
            title: "Never Gonna Give You Up".into(),
            artist: "Rick Astley".into(),
            url: "https://music.youtube.com/watch?v=dQw4w9WgXcQ".into(),
        };
        let share_req_json = serde_json::to_value(&share_req).unwrap();
        assert_eq!(share_req_json["title"], "Never Gonna Give You Up");
        assert_eq!(share_req_json["artist"], "Rick Astley");
        assert_eq!(
            share_req_json["url"],
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ"
        );
        assert_eq!(
            serde_json::from_value::<ShareTrackRequest>(share_req_json).unwrap(),
            share_req
        );

        // 8. ShareTrackResponse
        let share_resp = ShareTrackResponse { shared: true };
        let share_resp_json = serde_json::to_value(&share_resp).unwrap();
        assert_eq!(share_resp_json["shared"], true);
        assert_eq!(
            serde_json::from_value::<ShareTrackResponse>(share_resp_json).unwrap(),
            share_resp
        );
        assert_eq!(
            serde_json::from_str::<ShareTrackResponse>("{}").unwrap(),
            ShareTrackResponse { shared: false }
        );

        // 9. AutomotiveItem & 10. AutomotiveSection & 11. SyncAutomotiveLibraryRequest
        let item = AutomotiveItem {
            id: "dQw4w9WgXcQ".into(),
            title: "Never Gonna Give You Up".into(),
            subtitle: "Rick Astley".into(),
            kind: "track".into(),
            artwork_url: Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg".into()),
        };
        let section = AutomotiveSection {
            id: "up_next".into(),
            title: "Up Next".into(),
            items: vec![item],
        };
        let sync_req = SyncAutomotiveLibraryRequest {
            sections: vec![section],
        };
        let sync_json = serde_json::to_value(&sync_req).unwrap();
        assert_eq!(sync_json["sections"][0]["id"], "up_next");
        assert_eq!(sync_json["sections"][0]["title"], "Up Next");
        assert_eq!(sync_json["sections"][0]["items"][0]["id"], "dQw4w9WgXcQ");
        assert_eq!(sync_json["sections"][0]["items"][0]["kind"], "track");
        assert_eq!(
            sync_json["sections"][0]["items"][0]["artworkUrl"],
            "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg"
        );
        assert_eq!(
            serde_json::from_value::<SyncAutomotiveLibraryRequest>(sync_json).unwrap(),
            sync_req
        );

        // 12. BackRequestedEvent & 13. AutomotivePlayEvent
        let back_evt = BackRequestedEvent { triggered: true };
        let back_evt_json = serde_json::to_value(&back_evt).unwrap();
        assert_eq!(back_evt_json["triggered"], true);
        assert_eq!(
            serde_json::from_value::<BackRequestedEvent>(back_evt_json).unwrap(),
            back_evt
        );
        assert_eq!(
            serde_json::from_str::<BackRequestedEvent>("{}").unwrap(),
            BackRequestedEvent { triggered: false }
        );

        let auto_evt = AutomotivePlayEvent {
            id: "PL_abc-123".into(),
            kind: "playlist".into(),
        };
        let auto_evt_json = serde_json::to_value(&auto_evt).unwrap();
        assert_eq!(auto_evt_json["id"], "PL_abc-123");
        assert_eq!(auto_evt_json["kind"], "playlist");
        assert_eq!(
            serde_json::from_value::<AutomotivePlayEvent>(auto_evt_json).unwrap(),
            auto_evt
        );

        // EmptyRequest & AckResponse
        assert_eq!(serde_json::to_string(&EmptyRequest {}).unwrap(), "{}");
        assert_eq!(
            serde_json::from_str::<AckResponse>("{}").unwrap(),
            AckResponse { ok: true }
        );
        assert_eq!(
            serde_json::from_str::<AckResponse>(r#"{"ok":false}"#).unwrap(),
            AckResponse { ok: false }
        );
        assert_eq!(
            serde_json::from_str::<Option<AckResponse>>("null").unwrap(),
            None
        );
    }

    #[test]
    fn validate_haptic_style_accepts_only_seven_styles() {
        for style in VALID_HAPTIC_STYLES {
            assert!(
                validate_haptic_style(style).is_ok(),
                "expected haptic style `{style}` to be valid"
            );
        }
        for invalid in [
            "",
            "SELECTION",
            "Light",
            "selection ",
            "buzz",
            "vibrate",
            "light\n",
        ] {
            assert!(
                validate_haptic_style(invalid).is_err(),
                "expected haptic style `{invalid:?}` to be rejected"
            );
        }
    }

    #[test]
    fn validate_glass_request_checks_style_and_finite_inset_bounds() {
        for style in VALID_GLASS_STYLES {
            for inset in [0.0, 144.0, MAX_GLASS_BOTTOM_INSET_PX] {
                let req = LiquidGlassRequest {
                    enabled: style != "off",
                    style: style.into(),
                    bottom_inset_px: inset,
                };
                assert!(validate_glass_request(&req).is_ok());
            }
        }

        let bad_cases = [
            LiquidGlassRequest {
                enabled: true,
                style: "frosted".into(),
                bottom_inset_px: 100.0,
            },
            LiquidGlassRequest {
                enabled: true,
                style: "REGULAR".into(),
                bottom_inset_px: 100.0,
            },
            LiquidGlassRequest {
                enabled: true,
                style: "regular".into(),
                bottom_inset_px: -0.1,
            },
            LiquidGlassRequest {
                enabled: true,
                style: "regular".into(),
                bottom_inset_px: 400.1,
            },
            LiquidGlassRequest {
                enabled: true,
                style: "clear".into(),
                bottom_inset_px: f64::NAN,
            },
            LiquidGlassRequest {
                enabled: true,
                style: "clear".into(),
                bottom_inset_px: f64::INFINITY,
            },
            LiquidGlassRequest {
                enabled: true,
                style: "clear".into(),
                bottom_inset_px: f64::NEG_INFINITY,
            },
        ];
        for req in bad_cases {
            assert!(
                validate_glass_request(&req).is_err(),
                "expected `{req:?}` to be rejected"
            );
        }
    }

    #[test]
    fn validate_share_url_strictly_allows_youtube_https_and_rejects_googlevideo() {
        let valid = [
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ",
            "https://MUSIC.YOUTUBE.COM/playlist?list=PL123",
            "https://music.youtube.com:443/watch?v=dQw4w9WgXcQ",
            "https://music.youtube.com/@artist",
        ];
        for url in valid {
            assert!(
                validate_share_url(url).is_ok(),
                "expected share URL `{url}` to be valid"
            );
        }

        let too_long = format!(
            "https://music.youtube.com/watch?v={}",
            "a".repeat(MAX_SHARE_URL_BYTES)
        );
        let rejected = [
            "",
            "https://googlevideo.com/videoplayback?expire=9999999999&sig=secret",
            "https://rr1---sn-4g5e6ns7.googlevideo.com/videoplayback?id=abc&sig=secret",
            "http://music.youtube.com/watch?v=dQw4w9WgXcQ",
            "http://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "http://youtu.be/dQw4w9WgXcQ",
            "https://youtube.com/watch?v=dQw4w9WgXcQ",
            "https://music.youtube.com.evil.com/watch?v=dQw4w9WgXcQ",
            "https://evilmusic.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://example.com/watch?v=dQw4w9WgXcQ",
            "https://music.youtube.com:8443/watch?v=dQw4w9WgXcQ",
            "https://music.youtube.com:80/watch?v=dQw4w9WgXcQ",
            "https://user:pass@music.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://@music.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://evil.com\\@music.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ\r\nX-Test: 1",
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ\0",
            " https://music.youtube.com/watch?v=dQw4w9WgXcQ",
            "javascript:alert(1)",
            "file:///etc/passwd",
            too_long.as_str(),
        ];
        for url in rejected {
            assert!(
                validate_share_url(url).is_err(),
                "expected share URL `{url:?}` to be rejected"
            );
        }
    }

    #[test]
    fn validate_share_request_enforces_bounds_and_url_allowlist() {
        let valid_with_artist = ShareTrackRequest {
            title: "Never Gonna Give You Up".into(),
            artist: "Rick Astley".into(),
            url: "https://music.youtube.com/watch?v=dQw4w9WgXcQ".into(),
        };
        assert!(validate_share_request(&valid_with_artist).is_ok());

        let valid_empty_artist = ShareTrackRequest {
            title: "Track Title".into(),
            artist: String::new(),
            url: "https://youtu.be/dQw4w9WgXcQ".into(),
        };
        assert!(validate_share_request(&valid_empty_artist).is_ok());

        // Empty or whitespace-only title rejected
        assert!(validate_share_request(&ShareTrackRequest {
            title: "   ".into(),
            artist: "Artist".into(),
            url: "https://music.youtube.com/watch?v=dQw4w9WgXcQ".into(),
        })
        .is_err());

        // Oversized title/artist rejected
        assert!(validate_share_request(&ShareTrackRequest {
            title: "a".repeat(MAX_SHARE_TEXT_BYTES + 1),
            artist: "Artist".into(),
            url: "https://music.youtube.com/watch?v=dQw4w9WgXcQ".into(),
        })
        .is_err());
        assert!(validate_share_request(&ShareTrackRequest {
            title: "Title".into(),
            artist: "a".repeat(MAX_SHARE_TEXT_BYTES + 1),
            url: "https://music.youtube.com/watch?v=dQw4w9WgXcQ".into(),
        })
        .is_err());

        // Control chars rejected
        assert!(validate_share_request(&ShareTrackRequest {
            title: "Bad\nTitle".into(),
            artist: "Artist".into(),
            url: "https://music.youtube.com/watch?v=dQw4w9WgXcQ".into(),
        })
        .is_err());
        assert!(validate_share_request(&ShareTrackRequest {
            title: "Title".into(),
            artist: "Bad\0Artist".into(),
            url: "https://music.youtube.com/watch?v=dQw4w9WgXcQ".into(),
        })
        .is_err());

        // googlevideo URL rejected
        assert!(validate_share_request(&ShareTrackRequest {
            title: "Title".into(),
            artist: "Artist".into(),
            url: "https://rr2---sn.googlevideo.com/videoplayback?sig=1".into(),
        })
        .is_err());
    }

    #[test]
    fn is_allowed_artwork_url_enforces_exact_nine_host_https_allowlist() {
        let valid = [
            "https://lh3.googleusercontent.com/abc=w544-h544-l90-rj",
            "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/a/600x600bb.jpg",
            "https://is2-ssl.mzstatic.com/image/thumb/a/600x600bb.jpg",
            "https://is3-ssl.mzstatic.com/image/thumb/a/600x600bb.jpg",
            "https://is4-ssl.mzstatic.com/image/thumb/a/600x600bb.jpg",
            "https://is5-ssl.mzstatic.com/image/thumb/a/600x600bb.jpg",
            "https://cdn-images.dzcdn.net/images/cover/abc/500x500.jpg",
            "https://e-cdns-images.dzcdn.net/images/cover/abc/500x500.jpg",
            "https://I.YTIMG.COM:443/vi/dQw4w9WgXcQ/hqdefault.jpg",
        ];
        for url in valid {
            assert!(
                is_allowed_artwork_url(url),
                "expected artwork URL `{url}` to be allowed"
            );
        }

        let rejected = [
            "",
            "http://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg",
            "https://is0-ssl.mzstatic.com/image/thumb/a/600x600bb.jpg",
            "https://is6-ssl.mzstatic.com/image/thumb/a/600x600bb.jpg",
            "https://rr1---sn.googlevideo.com/thumb.jpg",
            "https://evil.example.com/art.jpg",
            "https://i.ytimg.com.evil.com/art.jpg",
            "https://i.ytimg.com:8443/vi/abc/hqdefault.jpg",
            "https://user:pass@i.ytimg.com/vi/abc/hqdefault.jpg",
            "https://@i.ytimg.com/vi/abc/hqdefault.jpg",
            "https://i.ytimg.com/vi/abc/hqdefault.jpg#frag",
            "https://i.ytimg.com",
            "https://i.ytimg.com/vi/has space.jpg",
            "https://i.ytimg.com/vi/abc\n.jpg",
            "https://evil.com\\@i.ytimg.com/vi/abc.jpg",
        ];
        for url in rejected {
            assert!(
                !is_allowed_artwork_url(url),
                "expected artwork URL `{url:?}` to be rejected"
            );
        }
    }

    #[test]
    fn hex_color_and_appearance_sanitization_work_correctly() {
        assert!(validate_hex_color("#6750a4"));
        assert!(validate_hex_color("#ABCDEF"));
        assert!(validate_hex_color("#000000"));
        for bad in ["", "6750a4", "#fff", "#6750a4ff", "#6750ag", "#6750a4 "] {
            assert!(!validate_hex_color(bad), "expected `{bad:?}` to fail");
        }

        let dirty = SystemAppearanceResponse {
            material_you_seed_hex: Some("#6750A4".into()),
            material_you_primary_hex: Some("not-a-color".into()),
            material_you_secondary_hex: Some("#123".into()),
            material_you_tertiary_hex: Some("#0A1b2C".into()),
            dynamic_type_scale: f32::NAN,
            reduced_transparency: true,
            reduced_motion: true,
            native_glass_available: true,
            dark_mode: false,
        };
        let clean = dirty.sanitized();
        assert_eq!(clean.material_you_seed_hex.as_deref(), Some("#6750a4"));
        assert_eq!(clean.material_you_primary_hex, None);
        assert_eq!(clean.material_you_secondary_hex, None);
        assert_eq!(clean.material_you_tertiary_hex.as_deref(), Some("#0a1b2c"));
        assert_eq!(clean.dynamic_type_scale, 1.0);
        assert!(clean.reduced_transparency);
        assert!(clean.reduced_motion);
        assert!(clean.native_glass_available);
        assert!(!clean.dark_mode);

        assert_eq!(clamp_dynamic_type_scale(0.2), MIN_DYNAMIC_TYPE_SCALE);
        assert_eq!(clamp_dynamic_type_scale(4.5), MAX_DYNAMIC_TYPE_SCALE);
        assert_eq!(clamp_dynamic_type_scale(1.3), 1.3);
        assert_eq!(clamp_dynamic_type_scale(f32::INFINITY), 1.0);
        assert_eq!(clamp_dynamic_type_scale(f32::NEG_INFINITY), 1.0);
    }

    #[test]
    fn sanitize_automotive_sections_enforces_bounds_ids_kinds_text_and_artwork() {
        let mut raw_sections = Vec::new();

        // Invalid section IDs / empty title should be dropped without consuming the 8-section cap
        raw_sections.push(AutomotiveSection {
            id: "../escape".into(),
            title: "Bad Section".into(),
            items: vec![],
        });
        raw_sections.push(AutomotiveSection {
            id: "empty_title".into(),
            title: "  \n\t\0  ".into(),
            items: vec![],
        });

        // Build 10 valid sections, first with > 50 items plus invalid items/control chars/bad artwork
        let mut mixed_items = vec![
            // Invalid ID -> dropped
            AutomotiveItem {
                id: "bad/id".into(),
                title: "Dropped".into(),
                subtitle: "Artist".into(),
                kind: "track".into(),
                artwork_url: None,
            },
            // Invalid kind -> dropped
            AutomotiveItem {
                id: "valid_id_1".into(),
                title: "Dropped Kind".into(),
                subtitle: "Artist".into(),
                kind: "podcast".into(),
                artwork_url: None,
            },
            // Empty sanitized title -> dropped
            AutomotiveItem {
                id: "valid_id_2".into(),
                title: "\0\r\n".into(),
                subtitle: "Artist".into(),
                kind: "track".into(),
                artwork_url: None,
            },
            // Valid item with control chars, overlong text, and disallowed artwork
            AutomotiveItem {
                id: "track_dirty".into(),
                title: format!("  \nTrack\0Title {}  ", "x".repeat(300)),
                subtitle: "  Artist\r\nName  ".into(),
                kind: "track".into(),
                artwork_url: Some("https://rr1---sn.googlevideo.com/thumb.jpg".into()),
            },
            // Valid item with allowlisted artwork
            AutomotiveItem {
                id: "album_clean".into(),
                title: "Album".into(),
                subtitle: "Band".into(),
                kind: "album".into(),
                artwork_url: Some("https://lh3.googleusercontent.com/cover=w544-h544".into()),
            },
        ];
        for idx in 0..60 {
            mixed_items.push(AutomotiveItem {
                id: format!("item_{idx}"),
                title: format!("Song {idx}"),
                subtitle: String::new(),
                kind: "playlist".into(),
                artwork_url: Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg".into()),
            });
        }
        raw_sections.push(AutomotiveSection {
            id: "up_next".into(),
            title: "  Up\nNext\0  ".into(),
            items: mixed_items,
        });

        for idx in 1..10 {
            raw_sections.push(AutomotiveSection {
                id: format!("sec_{idx}"),
                title: format!("Section {idx}"),
                items: vec![],
            });
        }

        let sanitized = sanitize_automotive_sections(raw_sections);
        assert_eq!(sanitized.len(), MAX_AUTOMOTIVE_SECTIONS);
        assert_eq!(sanitized[0].id, "up_next");
        assert_eq!(sanitized[0].title, "UpNext");
        assert_eq!(sanitized[0].items.len(), MAX_AUTOMOTIVE_ITEMS_PER_SECTION);

        let dirty_item = &sanitized[0].items[0];
        assert_eq!(dirty_item.id, "track_dirty");
        assert_eq!(dirty_item.title.chars().count(), MAX_AUTOMOTIVE_TEXT_CHARS);
        assert!(!dirty_item.title.chars().any(char::is_control));
        assert_eq!(dirty_item.subtitle, "ArtistName");
        assert_eq!(dirty_item.artwork_url, None);

        let clean_item = &sanitized[0].items[1];
        assert_eq!(clean_item.id, "album_clean");
        assert_eq!(clean_item.kind, "album");
        assert_eq!(
            clean_item.artwork_url.as_deref(),
            Some("https://lh3.googleusercontent.com/cover=w544-h544")
        );

        // AutomotivePlayEvent validation
        assert!(AutomotivePlayEvent {
            id: "dQw4w9WgXcQ".into(),
            kind: "track".into(),
        }
        .is_valid());
        assert!(!AutomotivePlayEvent {
            id: "../evil".into(),
            kind: "track".into(),
        }
        .is_valid());
        assert!(!AutomotivePlayEvent {
            id: "dQw4w9WgXcQ".into(),
            kind: "unknown".into(),
        }
        .is_valid());
    }

    #[test]
    fn desktop_handle_and_mock_bridge_validate_and_return_expected_defaults() {
        // Desktop handle returns safe defaults and still validates requests
        let desktop = KokisPlatform::<tauri::Wry>::default();
        assert!(desktop.trigger_haptic("selection").is_ok());
        assert!(desktop.trigger_haptic("invalid").is_err());

        let desktop_appearance = desktop.get_system_appearance().unwrap();
        assert_eq!(
            desktop_appearance,
            SystemAppearanceResponse::desktop_default()
        );
        assert!(desktop_appearance.dark_mode);
        assert_eq!(desktop_appearance.dynamic_type_scale, 1.0);
        assert!(!desktop_appearance.native_glass_available);

        assert!(desktop.set_system_bar_style(true).is_ok());
        assert_eq!(
            desktop
                .configure_liquid_glass(LiquidGlassRequest {
                    enabled: true,
                    style: "regular".into(),
                    bottom_inset_px: 144.0,
                })
                .unwrap(),
            LiquidGlassResponse {
                applied: false,
                native_glass_available: false,
            }
        );
        assert!(desktop
            .configure_liquid_glass(LiquidGlassRequest {
                enabled: true,
                style: "bad".into(),
                bottom_inset_px: 10.0,
            })
            .is_err());

        assert!(desktop.set_can_go_back(true).is_ok());
        assert_eq!(
            desktop
                .share_track(ShareTrackRequest {
                    title: "Song".into(),
                    artist: "Artist".into(),
                    url: "https://music.youtube.com/watch?v=dQw4w9WgXcQ".into(),
                })
                .unwrap(),
            ShareTrackResponse { shared: false }
        );
        assert!(desktop
            .share_track(ShareTrackRequest {
                title: "Song".into(),
                artist: "Artist".into(),
                url: "https://rr1---sn.googlevideo.com/videoplayback?sig=x".into(),
            })
            .is_err());
        assert!(desktop.sync_automotive_library(vec![]).is_ok());

        // Mock bridge via Arc<T> trait impl verifies Send + Sync + full command wiring
        let mock = Arc::new(MockPlatformBridge::new());
        let bridge: Arc<dyn NativePlatformBridge> = mock.clone();

        bridge.trigger_haptic("success").unwrap();
        let appearance = bridge.get_system_appearance().unwrap();
        assert_eq!(appearance.material_you_seed_hex.as_deref(), Some("#6750a4"));
        assert!(appearance.native_glass_available);

        bridge.set_system_bar_style(false).unwrap();
        let glass = bridge
            .configure_liquid_glass(LiquidGlassRequest {
                enabled: true,
                style: "clear".into(),
                bottom_inset_px: 120.0,
            })
            .unwrap();
        assert!(glass.applied);
        assert!(glass.native_glass_available);

        bridge.set_can_go_back(true).unwrap();
        let shared = bridge
            .share_track(ShareTrackRequest {
                title: "Song".into(),
                artist: "Artist".into(),
                url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(),
            })
            .unwrap();
        assert!(shared.shared);

        bridge
            .sync_automotive_library(vec![AutomotiveSection {
                id: "up_next".into(),
                title: "Up Next".into(),
                items: vec![AutomotiveItem {
                    id: "dQw4w9WgXcQ".into(),
                    title: "Song".into(),
                    subtitle: "Artist".into(),
                    kind: "track".into(),
                    artwork_url: Some("https://evil.example.com/bad.jpg".into()),
                }],
            }])
            .unwrap();

        let state = mock.state.lock().unwrap();
        assert_eq!(state.haptics, vec!["success"]);
        assert_eq!(state.system_bars, vec![false]);
        assert_eq!(state.glass_requests.len(), 1);
        assert_eq!(state.can_go_back_calls, vec![true]);
        assert_eq!(state.share_requests.len(), 1);
        assert_eq!(state.automotive_syncs.len(), 1);
        assert_eq!(state.automotive_syncs[0][0].items[0].artwork_url, None);
    }
}
