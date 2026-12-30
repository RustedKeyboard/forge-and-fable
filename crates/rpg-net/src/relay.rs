use std::str::FromStr;

use iroh::{RelayConfig, RelayMap, RelayMode, RelayUrl};

use crate::error::NetError;

/// Default self-hosted Forge & Fable `iroh-relay` v1.7.0 server.
///
/// Supports HTTPS/WebSocket on `443/tcp` (valid Let's Encrypt TLSv1.3 cert) and
/// QUIC Address Discovery (QAD) on default `7842/udp` (configured automatically by
/// `RelayConfig::from(url)` with no custom port override needed).
pub const DEFAULT_RELAY_URL: &str = "https://ffrelay.rustedkeyboard.com/";

/// Primary environment variable that overrides the configured relay URL.
pub const RELAY_URL_ENV_VAR: &str = "FORGE_FABLE_RELAY_URL";

/// Secondary environment variable fallback for overriding the relay URL.
pub const RELAY_URL_FALLBACK_ENV_VAR: &str = "IROH_RELAY_URL";

/// Optional environment variable for a shared bearer auth token when the relay
/// server is locked down (`access = "token"`). Unset while `access = "everyone"`.
pub const RELAY_AUTH_TOKEN_ENV_VAR: &str = "FORGE_FABLE_RELAY_AUTH_TOKEN";

/// Configuration controlling how Forge & Fable builds its custom `iroh::RelayMap`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrohRelaySettings {
    /// Custom self-hosted relay URL. `None` disables relay usage (LAN/loopback only).
    pub relay_url: Option<String>,
    /// Optional shared bearer auth token attached via `RelayConfig::with_auth_token(...)`.
    pub auth_token: Option<String>,
}

impl Default for IrohRelaySettings {
    fn default() -> Self {
        Self {
            relay_url: Some(DEFAULT_RELAY_URL.to_string()),
            auth_token: None,
        }
    }
}

impl IrohRelaySettings {
    /// Disables relay servers entirely (used for offline LAN-only mode and deterministic unit tests).
    pub fn disabled() -> Self {
        Self {
            relay_url: None,
            auth_token: None,
        }
    }

    /// Creates relay settings pointing to a specific URL with an optional bearer auth token.
    pub fn custom(relay_url: impl Into<String>, auth_token: Option<String>) -> Self {
        let trimmed = relay_url.into().trim().to_string();
        Self {
            relay_url: if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            },
            auth_token: auth_token.and_then(|t| {
                let s = t.trim().to_string();
                if s.is_empty() { None } else { Some(s) }
            }),
        }
    }

    /// Resolves effective relay settings from environment overrides, persisted settings,
    /// and the default self-hosted relay URL (`DEFAULT_RELAY_URL`).
    pub fn resolve(configured_url: Option<&str>, configured_auth_token: Option<&str>) -> Self {
        let relay_url = resolve_effective_relay_url(configured_url);
        let auth_token = resolve_relay_auth_token(configured_auth_token);
        Self {
            relay_url,
            auth_token,
        }
    }
}

/// Validates and parses a user/env-supplied relay URL into an `iroh::RelayUrl`.
pub fn validate_relay_url(raw: &str) -> Result<RelayUrl, NetError> {
    let trimmed = raw.trim();
    if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
        return Err(NetError::Relay(format!(
            "iroh relay URL '{trimmed}' must start with https:// or http://"
        )));
    }
    RelayUrl::from_str(trimmed)
        .map_err(|e| NetError::Relay(format!("invalid iroh relay URL '{trimmed}': {e}")))
}

/// Resolves the effective relay URL with precedence:
/// 1. `FORGE_FABLE_RELAY_URL` env var (if set; `"none"` / `"disabled"` disables relay)
/// 2. `IROH_RELAY_URL` env var (if set; `"none"` / `"disabled"` disables relay)
/// 3. `configured_url` from settings (`Some("")` explicitly disables relay for LAN-only mode)
/// 4. `DEFAULT_RELAY_URL` (`https://ffrelay.rustedkeyboard.com/`)
pub fn resolve_effective_relay_url(configured_url: Option<&str>) -> Option<String> {
    resolve_effective_relay_url_from_lookup(configured_url, |name| std::env::var(name).ok())
}

pub(crate) fn resolve_effective_relay_url_from_lookup<F>(
    configured_url: Option<&str>,
    env_lookup: F,
) -> Option<String>
where
    F: Fn(&str) -> Option<String>,
{
    for var in [RELAY_URL_ENV_VAR, RELAY_URL_FALLBACK_ENV_VAR] {
        if let Some(val) = env_lookup(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                if trimmed.eq_ignore_ascii_case("none")
                    || trimmed.eq_ignore_ascii_case("disabled")
                {
                    return None;
                }
                return Some(trimmed.to_string());
            }
        }
    }

    match configured_url {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        None => Some(DEFAULT_RELAY_URL.to_string()),
    }
}

/// Resolves the optional relay bearer auth token (`FORGE_FABLE_RELAY_AUTH_TOKEN` overrides config).
pub fn resolve_relay_auth_token(configured_token: Option<&str>) -> Option<String> {
    if let Ok(env_token) = std::env::var(RELAY_AUTH_TOKEN_ENV_VAR) {
        let trimmed = env_token.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    configured_token.and_then(|raw| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

/// Constructs an `iroh::RelayConfig` using `RelayConfig::from(url)` (which automatically
/// enables QUIC Address Discovery on default UDP port `7842`) and attaches `.with_auth_token(...)`
/// if an auth token is supplied.
pub fn build_relay_config(
    relay_url: &str,
    auth_token: Option<&str>,
) -> Result<RelayConfig, NetError> {
    let url = validate_relay_url(relay_url)?;
    let config = RelayConfig::from(url);
    let config = match auth_token.map(str::trim).filter(|t| !t.is_empty()) {
        Some(token) => config.with_auth_token(token),
        None => config,
    };
    Ok(config)
}

/// Builds a single-entry `iroh::RelayMap` containing strictly the configured self-hosted relay.
pub fn build_relay_map(
    relay_url: &str,
    auth_token: Option<&str>,
) -> Result<RelayMap, NetError> {
    let config = build_relay_config(relay_url, auth_token)?;
    Ok(RelayMap::from(config))
}

/// Converts [`IrohRelaySettings`] into an `iroh::RelayMode` (`Custom` or `Disabled`).
pub fn build_relay_mode(settings: &IrohRelaySettings) -> Result<RelayMode, NetError> {
    match settings
        .relay_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
    {
        Some(url) => {
            let map = build_relay_map(url, settings.auth_token.as_deref())?;
            Ok(RelayMode::Custom(map))
        }
        None => Ok(RelayMode::Disabled),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_relay_config_uses_self_hosted_url_with_default_qad_and_no_token() {
        let cfg = build_relay_config(DEFAULT_RELAY_URL, None).unwrap();
        assert_eq!(cfg.url.to_string(), DEFAULT_RELAY_URL);
        assert_eq!(cfg.quic.as_ref().map(|q| q.port), Some(7842));
        assert_eq!(cfg.auth_token, None);

        let map = build_relay_map(DEFAULT_RELAY_URL, None).unwrap();
        let urls: Vec<RelayUrl> = map.urls();
        assert_eq!(urls.len(), 1);
        assert_eq!(urls[0].to_string(), DEFAULT_RELAY_URL);
    }

    #[test]
    fn relay_config_attaches_auth_token_when_provided() {
        let cfg = build_relay_config(DEFAULT_RELAY_URL, Some("  secret-bearer-token  ")).unwrap();
        assert_eq!(cfg.auth_token.as_deref(), Some("secret-bearer-token"));
        assert_eq!(cfg.quic.as_ref().map(|q| q.port), Some(7842));

        let map = build_relay_map(DEFAULT_RELAY_URL, Some("secret-bearer-token")).unwrap();
        let stored = map.get(&cfg.url).expect("relay present in map");
        assert_eq!(stored.auth_token.as_deref(), Some("secret-bearer-token"));
    }

    #[test]
    fn relay_url_validation_rejects_non_http_schemes() {
        assert!(validate_relay_url("wss://ffrelay.rustedkeyboard.com/").is_err());
        assert!(validate_relay_url("not-a-url").is_err());
        assert!(validate_relay_url("").is_err());
        assert!(validate_relay_url("https://ffrelay.rustedkeyboard.com/").is_ok());
    }

    #[test]
    fn env_override_precedence_and_disable_sentinel() {
        // Primary env var beats fallback and configured setting.
        let resolved = resolve_effective_relay_url_from_lookup(
            Some("https://configured.example/"),
            |k| match k {
                RELAY_URL_ENV_VAR => Some("https://primary.example/".into()),
                RELAY_URL_FALLBACK_ENV_VAR => Some("https://fallback.example/".into()),
                _ => None,
            },
        );
        assert_eq!(resolved.as_deref(), Some("https://primary.example/"));

        // Secondary env var beats configured setting when primary is unset.
        let resolved = resolve_effective_relay_url_from_lookup(
            Some("https://configured.example/"),
            |k| match k {
                RELAY_URL_FALLBACK_ENV_VAR => Some("https://fallback.example/".into()),
                _ => None,
            },
        );
        assert_eq!(resolved.as_deref(), Some("https://fallback.example/"));

        // "disabled" sentinel disables relay cleanly.
        let disabled = resolve_effective_relay_url_from_lookup(
            Some("https://configured.example/"),
            |k| match k {
                RELAY_URL_ENV_VAR => Some("disabled".into()),
                _ => None,
            },
        );
        assert_eq!(disabled, None);

        // No env vars -> configured setting; None -> DEFAULT_RELAY_URL; Some("") -> disabled.
        assert_eq!(
            resolve_effective_relay_url_from_lookup(Some("https://custom.example/"), |_| None)
                .as_deref(),
            Some("https://custom.example/")
        );
        assert_eq!(
            resolve_effective_relay_url_from_lookup(None, |_| None).as_deref(),
            Some(DEFAULT_RELAY_URL)
        );
        assert_eq!(
            resolve_effective_relay_url_from_lookup(Some("   "), |_| None),
            None
        );
    }

    #[test]
    fn build_relay_mode_returns_custom_or_disabled() {
        let custom = build_relay_mode(&IrohRelaySettings::default()).unwrap();
        match custom {
            RelayMode::Custom(map) => {
                let urls: Vec<RelayUrl> = map.urls();
                assert_eq!(urls.len(), 1);
                assert_eq!(urls[0].to_string(), DEFAULT_RELAY_URL);
            }
            other => panic!("expected RelayMode::Custom, got {other:?}"),
        }

        let disabled = build_relay_mode(&IrohRelaySettings::disabled()).unwrap();
        assert!(matches!(disabled, RelayMode::Disabled));
    }
}
