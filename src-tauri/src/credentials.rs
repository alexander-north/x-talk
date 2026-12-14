use crate::domain::*;
pub const PROVIDERS: [&str; 6] = [
    "openai",
    "openrouter",
    "assemblyai",
    "elevenlabs",
    "deepgram",
    "anthropic",
];
pub trait CredentialStore: Send + Sync {
    fn get(&self, provider: &str) -> Result<String>;
    /// Whether a key is stored, with the same errors as [`CredentialStore::get`]. Use this
    /// for status and pre-flight checks; read the key only when a provider is called. The
    /// macOS Keychain answers it from item attributes, so it never shows an access prompt.
    fn exists(&self, provider: &str) -> Result<()> {
        self.get(provider).map(|_| ())
    }
    fn set(&self, provider: &str, key: &str) -> Result<()>;
    fn delete(&self, provider: &str) -> Result<()>;
}
pub struct NativeCredentials;
fn check(provider: &str) -> Result<()> {
    if !PROVIDERS.contains(&provider) {
        return Err(AppError::input("Unknown credential provider."));
    }
    Ok(())
}
pub fn display_name(provider: &str) -> &str {
    match provider {
        "openai" => "OpenAI",
        "openrouter" => "OpenRouter",
        "assemblyai" => "AssemblyAI",
        "elevenlabs" => "ElevenLabs",
        "deepgram" => "Deepgram",
        "anthropic" => "Anthropic",
        other => other,
    }
}
pub fn missing_key_message(provider: &str) -> String {
    format!(
        "Add your {} API key in Settings → API Keys.",
        display_name(provider)
    )
}
#[cfg(windows)]
mod native {
    use super::*;
    use windows_sys::Win32::{
        Foundation::{GetLastError, ERROR_NOT_FOUND},
        Security::Credentials::*,
    };
    fn target(provider: &str) -> Vec<u16> {
        format!("x-talk/{provider}\0").encode_utf16().collect()
    }
    impl CredentialStore for NativeCredentials {
        fn get(&self, provider: &str) -> Result<String> {
            check(provider)?;
            let target = target(provider);
            let mut ptr = std::ptr::null_mut();
            unsafe {
                if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr) == 0 {
                    return Err(AppError::new(
                        "credentials",
                        "missing_key",
                        missing_key_message(provider),
                    ));
                }
                let bytes = std::slice::from_raw_parts(
                    (*ptr).CredentialBlob,
                    (*ptr).CredentialBlobSize as usize,
                );
                let key = String::from_utf8(bytes.to_vec()).map_err(|_| {
                    AppError::new(
                        "credentials",
                        "invalid_key",
                        "Stored API key is invalid. Replace it.",
                    )
                });
                CredFree(ptr.cast());
                key
            }
        }
        fn set(&self, provider: &str, key: &str) -> Result<()> {
            check(provider)?;
            valid_key(key)?;
            let mut target = target(provider);
            let mut user: Vec<u16> = "x-talk\0".encode_utf16().collect();
            let mut bytes = key.trim().as_bytes().to_vec();
            let mut cred: CREDENTIALW = unsafe { std::mem::zeroed() };
            cred.Type = CRED_TYPE_GENERIC;
            cred.TargetName = target.as_mut_ptr();
            cred.CredentialBlobSize = bytes.len() as u32;
            cred.CredentialBlob = bytes.as_mut_ptr();
            cred.Persist = CRED_PERSIST_LOCAL_MACHINE;
            cred.UserName = user.as_mut_ptr();
            let ok = unsafe { CredWriteW(&cred, 0) };
            bytes.fill(0);
            if ok == 0 {
                return Err(AppError::new(
                    "credentials",
                    "write",
                    "Windows Credential Manager could not save the key.",
                ));
            }
            Ok(())
        }
        fn delete(&self, provider: &str) -> Result<()> {
            check(provider)?;
            let target = target(provider);
            unsafe {
                if CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) == 0
                    && GetLastError() != ERROR_NOT_FOUND
                {
                    return Err(AppError::new(
                        "credentials",
                        "delete",
                        "Windows Credential Manager could not delete the key.",
                    ));
                }
            }
            Ok(())
        }
    }
}
/// Keychain service shared by every stored API key. Matches the bundle identifier, so the
/// login keychain shows the items under the app that owns them.
#[cfg(any(target_os = "macos", test))]
const KEYCHAIN_SERVICE: &str = "com.xander.xtalk";
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn valid_key(key: &str) -> Result<()> {
    if key.trim().is_empty() || key.len() > 2500 || key.chars().any(char::is_control) {
        return Err(AppError::input("Enter a valid API key."));
    }
    Ok(())
}
#[cfg(any(test, target_os = "macos"))]
/// Keys read this session. Each keychain read of an item this build did not create can
/// show a password prompt, and one dictation reads a key once per provider request, so
/// the app reads each key from the keychain at most once per launch.
#[derive(Default)]
struct Cached(std::sync::Mutex<std::collections::HashMap<String, String>>);
#[cfg(any(test, target_os = "macos"))]
impl Cached {
    /// The lock is held across `read` so concurrent requests share one prompt.
    fn get(&self, provider: &str, read: impl FnOnce() -> Result<String>) -> Result<String> {
        let mut keys = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(key) = keys.get(provider) {
            return Ok(key.clone());
        }
        let key = read()?;
        keys.insert(provider.to_owned(), key.clone());
        Ok(key)
    }
    // Hold the same lock as get() throughout the Keychain mutation. A reader
    // must never repopulate the cache with the old key during replacement.
    fn change(
        &self,
        provider: &str,
        replacement: Option<&str>,
        write: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let mut keys = self.0.lock().unwrap_or_else(|e| e.into_inner());
        write()?;
        match replacement {
            Some(key) => {
                keys.insert(provider.to_owned(), key.trim().to_owned());
            }
            None => {
                keys.remove(provider);
            }
        }
        Ok(())
    }
}
#[cfg(target_os = "macos")]
mod native {
    //! Generic passwords in the login keychain: service = bundle identifier, account = provider.
    use super::*;
    use security_framework::item::{ItemClass, ItemSearchOptions, Limit};
    use security_framework::passwords::{
        delete_generic_password, generic_password, set_generic_password, PasswordOptions,
    };
    /// `errSecItemNotFound` from Security.framework's SecBase.h.
    const ITEM_NOT_FOUND: i32 = -25300;
    fn read_failed(status: i32) -> AppError {
        tracing::warn!(status, "keychain_read_failed");
        AppError::new(
            "credentials",
            "read",
            "macOS Keychain could not read the key. Unlock the login keychain or allow x-talk access, then try again.",
        )
    }
    /// One keychain service. The app uses [`KEYCHAIN_SERVICE`]; tests use their own.
    pub(super) struct Keychain(pub(super) &'static str);
    impl CredentialStore for Keychain {
        fn get(&self, provider: &str) -> Result<String> {
            check(provider)?;
            let bytes =
                match generic_password(PasswordOptions::new_generic_password(self.0, provider)) {
                    Ok(bytes) => bytes,
                    Err(e) if e.code() == ITEM_NOT_FOUND => {
                        return Err(AppError::new(
                            "credentials",
                            "missing_key",
                            missing_key_message(provider),
                        ))
                    }
                    Err(e) => return Err(read_failed(e.code())),
                };
            String::from_utf8(bytes).map_err(|_| {
                AppError::new(
                    "credentials",
                    "invalid_key",
                    "Stored API key is invalid. Replace it.",
                )
            })
        }
        /// Attributes only (no `kSecReturnData`): legacy keychain ACLs guard the secret, not
        /// the attributes, so this does not prompt even when the ad-hoc signature changed.
        fn exists(&self, provider: &str) -> Result<()> {
            check(provider)?;
            let mut query = ItemSearchOptions::new();
            query
                .class(ItemClass::generic_password())
                .service(self.0)
                .account(provider)
                .load_attributes(true)
                .limit(Limit::Max(1));
            match query.search() {
                Ok(_) => Ok(()),
                Err(e) if e.code() == ITEM_NOT_FOUND => Err(AppError::new(
                    "credentials",
                    "missing_key",
                    missing_key_message(provider),
                )),
                Err(e) => Err(read_failed(e.code())),
            }
        }
        fn set(&self, provider: &str, key: &str) -> Result<()> {
            check(provider)?;
            valid_key(key)?;
            // Create or update in place. Never discard a working key before a
            // replacement has been accepted by the login keychain.
            set_generic_password(self.0, provider, key.trim().as_bytes()).map_err(|e| {
                tracing::warn!(status = e.code(), "keychain_write_failed");
                AppError::new(
                    "credentials",
                    "write",
                    "macOS Keychain could not save the key.",
                )
            })
        }
        fn delete(&self, provider: &str) -> Result<()> {
            check(provider)?;
            match delete_generic_password(self.0, provider) {
                Err(e) if e.code() != ITEM_NOT_FOUND => {
                    tracing::warn!(status = e.code(), "keychain_delete_failed");
                    Err(AppError::new(
                        "credentials",
                        "delete",
                        "macOS Keychain could not delete the key.",
                    ))
                }
                _ => Ok(()),
            }
        }
    }
    static SESSION: std::sync::LazyLock<Cached> = std::sync::LazyLock::new(Cached::default);
    impl CredentialStore for NativeCredentials {
        fn get(&self, provider: &str) -> Result<String> {
            SESSION.get(provider, || Keychain(KEYCHAIN_SERVICE).get(provider))
        }
        fn exists(&self, provider: &str) -> Result<()> {
            Keychain(KEYCHAIN_SERVICE).exists(provider)
        }
        fn set(&self, provider: &str, key: &str) -> Result<()> {
            SESSION.change(provider, Some(key), || {
                Keychain(KEYCHAIN_SERVICE).set(provider, key)
            })
        }
        fn delete(&self, provider: &str) -> Result<()> {
            SESSION.change(provider, None, || {
                Keychain(KEYCHAIN_SERVICE).delete(provider)
            })
        }
    }
}
/// Development builds on other platforms (Linux) have no native secret store.
#[cfg(not(any(windows, target_os = "macos")))]
impl CredentialStore for NativeCredentials {
    fn get(&self, p: &str) -> Result<String> {
        check(p)?;
        Err(AppError::new("credentials","missing_key","Credential storage is supported on Windows and macOS. This build is for development verification."))
    }
    fn set(&self, p: &str, _: &str) -> Result<()> {
        self.get(p).map(|_| ())
    }
    fn delete(&self, p: &str) -> Result<()> {
        self.get(p).map(|_| ())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn key_validation_rejects_blank_oversized_and_control_characters() {
        assert!(valid_key("sk-test").is_ok());
        assert!(valid_key("  ").is_err());
        assert!(valid_key("a\nb").is_err());
        assert!(valid_key(&"x".repeat(2501)).is_err());
    }
    /// Writes to the login keychain under a separate test service, never the app's keys.
    /// Ignored by default: a locked keychain or a CI runner without a login keychain can
    /// block or prompt. Run on a Mac with `cargo test keychain -- --ignored`.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "Uses the login keychain; may prompt or fail on locked/headless keychains."]
    fn keychain_round_trip_replaces_and_deletes_like_credential_manager() {
        let store = native::Keychain("com.xander.xtalk.tests");
        let _ = store.delete("openai");
        assert_eq!(store.get("openai").unwrap_err().category, "missing_key");
        assert_eq!(store.exists("openai").unwrap_err().category, "missing_key");
        store.set("openai", " sk-first ").unwrap();
        store.exists("openai").unwrap();
        assert_eq!(store.get("openai").unwrap(), "sk-first");
        store.set("openai", "sk-second").unwrap();
        assert_eq!(store.get("openai").unwrap(), "sk-second");
        store.delete("openai").unwrap();
        store.delete("openai").unwrap();
        assert_eq!(store.get("openai").unwrap_err().category, "missing_key");
        assert!(store.exists("openai").is_err());
        assert!(store.set("unknown", "sk").is_err());
        assert!(store.set("openai", "a\nb").is_err());
    }
    #[test]
    fn session_cache_reads_each_key_once_until_it_changes() {
        let cache = Cached::default();
        let reads = std::cell::Cell::new(0);
        let read = || {
            reads.set(reads.get() + 1);
            Ok(format!("sk-{}", reads.get()))
        };
        assert_eq!(cache.get("openai", read).unwrap(), "sk-1");
        assert_eq!(cache.get("openai", read).unwrap(), "sk-1");
        assert_eq!(cache.get("anthropic", read).unwrap(), "sk-2");
        cache.change("openai", None, || Ok(())).unwrap();
        assert_eq!(cache.get("openai", read).unwrap(), "sk-3");
        // A failed read is not remembered, so the next request asks the keychain again.
        cache.change("openai", None, || Ok(())).unwrap();
        assert!(cache
            .get("openai", || Err(AppError::input("locked")))
            .is_err());
        assert_eq!(cache.get("openai", read).unwrap(), "sk-4");
    }
    #[test]
    fn keychain_mutations_exclude_reads_and_only_commit_on_success() {
        let cache = Cached::default();
        let saved = || {
            cache
                .get("openai", || panic!("expected a cached key"))
                .unwrap()
        };
        cache.get("openai", || Ok("old".into())).unwrap();
        for replacement in [Some("new"), None] {
            assert!(cache
                .change("openai", replacement, || {
                    assert!(cache.0.try_lock().is_err());
                    Err(AppError::input("locked"))
                })
                .is_err());
            assert_eq!(saved(), "old");
        }
        cache
            .change("openai", Some(" new "), || {
                assert!(cache.0.try_lock().is_err());
                Ok(())
            })
            .unwrap();
        assert_eq!(saved(), "new");
        cache
            .change("openai", None, || {
                assert!(cache.0.try_lock().is_err());
                Ok(())
            })
            .unwrap();
        assert!(cache
            .get("openai", || Err(AppError::input("missing")))
            .is_err());
    }
    #[test]
    fn keychain_service_matches_the_bundle_identifier() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["identifier"], KEYCHAIN_SERVICE);
    }
    #[test]
    fn missing_key_message_names_provider_and_settings_location() {
        assert_eq!(
            missing_key_message("openai"),
            "Add your OpenAI API key in Settings → API Keys."
        );
        for provider in PROVIDERS {
            assert_ne!(display_name(provider), provider);
        }
    }
}
