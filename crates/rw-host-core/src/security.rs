// SPDX-License-Identifier: GPL-3.0-only
//! TurboWarp security manager capability policy.
//!
//! Ported from `web/security-manager.js` and
//! `reference/scratch-gui/src/containers/tw-security-manager.jsx` (GPL-3.0).

use std::collections::HashSet;

use rw_core::SecurityPromptKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;

// Exact protocol allowlists from `web/security-manager.js:3-27`.
const FETCHABLE_PROTOCOLS: &[&str] = &["http", "https", "data", "blob", "ws", "wss"];
const VISITABLE_PROTOCOLS: &[&str] = &[
    "http",
    "https",
    "data",
    "blob",
    "mailto",
    "steam",
    "calculator",
];
const EMBEDDABLE_PROTOCOLS: &[&str] = &["http", "https", "data", "blob"];

// Exact trusted extension URL prefixes from `web/security-manager.js:29-32`.
const TRUSTED_EXTENSION_PREFIXES: &[&str] = &[
    "https://extensions.turbowarp.org/",
    "http://localhost:8000/",
];

/// Every TurboWarp security capability evaluated by the host security manager.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SecurityCapability {
    LoadExtension { url: String },
    UnsandboxExtension { url: String },
    Fetch { url: String },
    OpenWindow { url: String },
    Redirect { url: String },
    Embed { url: String },
    Download { url: String, name: String },
    RecordAudio,
    RecordVideo,
    ReadClipboard,
    Notify,
    Geolocate,
}

impl SecurityCapability {
    /// Map this capability to the matching `rw-core` security modal prompt kind.
    pub fn prompt_kind(&self) -> SecurityPromptKind {
        match self {
            Self::LoadExtension { .. } | Self::UnsandboxExtension { .. } => {
                SecurityPromptKind::LoadExtension
            }
            Self::Fetch { .. } => SecurityPromptKind::Fetch,
            Self::OpenWindow { .. } => SecurityPromptKind::OpenWindow,
            Self::Redirect { .. } => SecurityPromptKind::Redirect,
            Self::Embed { .. } => SecurityPromptKind::Embed,
            Self::Download { .. } => SecurityPromptKind::Download,
            Self::RecordAudio => SecurityPromptKind::RecordAudio,
            Self::RecordVideo => SecurityPromptKind::RecordVideo,
            Self::ReadClipboard => SecurityPromptKind::ReadClipboard,
            Self::Notify => SecurityPromptKind::Notify,
            Self::Geolocate => SecurityPromptKind::Geolocate,
        }
    }
}

/// Result of evaluating a [`SecurityCapability`] against [`SecurityPolicy`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SecurityDecision {
    Allow,
    Deny,
    PromptUser,
}

/// Extension sandbox execution mode (`web/security-manager.js:198-203`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SandboxMode {
    Iframe,
    Unsandboxed,
}

/// Minimal RFC 3986 / WHATWG URL breakdown sufficient for security policy checks without
/// adding an external URL crate.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ParsedUrl {
    /// Lowercase scheme without trailing colon (e.g. `"https"`, `"data"`).
    scheme: String,
    /// Lowercase `host[:port]` (default ports stripped) for hierarchical network URLs.
    host: Option<String>,
    /// `"scheme://host[:port]"` for hierarchical network URLs, empty otherwise.
    origin: String,
    /// Pathname starting with `/` for hierarchical URLs, or opaque body for non-hierarchical URLs.
    pathname: String,
    /// Original URL string.
    href: String,
}

fn default_port_for_scheme(scheme: &str) -> Option<&'static str> {
    match scheme {
        "http" | "ws" => Some("80"),
        "https" | "wss" => Some("443"),
        _ => None,
    }
}

fn is_valid_scheme(scheme: &str) -> bool {
    let mut chars = scheme.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn parse_url(raw: &str, allowed_protocols: &[&str]) -> Option<ParsedUrl> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return None;
    }
    let colon = trimmed.find(':')?;
    let raw_scheme = &trimmed[..colon];
    if !is_valid_scheme(raw_scheme) {
        return None;
    }
    let scheme = raw_scheme.to_ascii_lowercase();
    if !allowed_protocols.contains(&scheme.as_str()) {
        return None;
    }

    let rest = &trimmed[colon + 1..];
    let is_network_scheme = matches!(scheme.as_str(), "http" | "https" | "ws" | "wss");
    if is_network_scheme {
        let after_slashes = rest.strip_prefix("//")?;
        let authority_end = after_slashes
            .find(['/', '?', '#'])
            .unwrap_or(after_slashes.len());
        let authority = &after_slashes[..authority_end];
        if authority.is_empty() {
            return None;
        }
        // Strip optional userinfo (`user:pass@host`) if present.
        let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
        if host_port.is_empty() {
            return None;
        }

        let (hostname, port_opt) = if host_port.starts_with('[') {
            let close = host_port.find(']')?;
            let host_part = &host_port[..=close];
            let remainder = &host_port[close + 1..];
            if remainder.is_empty() {
                (host_part.to_ascii_lowercase(), None)
            } else {
                let port_str = remainder.strip_prefix(':')?;
                if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                let _: u16 = port_str.parse().ok()?;
                (host_part.to_ascii_lowercase(), Some(port_str))
            }
        } else if let Some((h, p)) = host_port.rsplit_once(':') {
            if h.is_empty() || h.contains(':') {
                return None;
            }
            if p.is_empty() {
                (h.to_ascii_lowercase(), None)
            } else {
                if !p.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                let _: u16 = p.parse().ok()?;
                (h.to_ascii_lowercase(), Some(p))
            }
        } else {
            (host_port.to_ascii_lowercase(), None)
        };

        if hostname.is_empty() || hostname.bytes().any(|b| b.is_ascii_whitespace()) {
            return None;
        }

        let normalized_port = match port_opt {
            Some(p) if default_port_for_scheme(&scheme) == Some(p) => None,
            other => other,
        };
        let host = match normalized_port {
            Some(p) => format!("{hostname}:{p}"),
            None => hostname,
        };
        let origin = format!("{scheme}://{host}");

        let path_and_more = &after_slashes[authority_end..];
        let path_end = path_and_more
            .find(['?', '#'])
            .unwrap_or(path_and_more.len());
        let raw_path = &path_and_more[..path_end];
        let pathname = if raw_path.is_empty() {
            "/".to_owned()
        } else {
            raw_path.to_owned()
        };

        return Some(ParsedUrl {
            scheme,
            host: Some(host),
            origin,
            pathname,
            href: trimmed.to_owned(),
        });
    }

    // Non-network schemes (`data:`, `blob:`, `mailto:`, `steam:`, `calculator:`).
    Some(ParsedUrl {
        scheme,
        host: None,
        origin: String::new(),
        pathname: rest.to_owned(),
        href: trimmed.to_owned(),
    })
}

/// Cloudflare `/cdn-cgi/` paths are always rejected (`web/security-manager.js:65-67`).
fn is_untrusted_path(pathname: &str) -> bool {
    let trimmed = pathname.trim_start_matches('/');
    if trimmed.len() == pathname.len() {
        return false;
    }
    trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("cdn-cgi/")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TriState {
    Unset,
    Allowed,
    Denied,
}

/// Stateful TurboWarp security policy evaluator with per-session approvals, one-shot grants,
/// denials, and session resets.
#[derive(Clone, Debug)]
pub struct SecurityPolicy {
    is_embedded: bool,
    generation: u64,
    /// Built-in or user-trusted unsandboxed extension URLs (kept across project loads unless reset).
    extensions_trusted_by_user: HashSet<String>,
    /// Extension URLs explicitly approved to run unsandboxed.
    unsandboxed_urls: HashSet<String>,
    /// Extension URLs approved for loading in the current session/project.
    project_approved_extensions: HashSet<String>,
    /// Built-in extension identifiers/URLs that are always trusted.
    builtin_extensions: HashSet<String>,
    /// Extension URLs explicitly denied in the current session.
    denied_extensions: HashSet<String>,
    /// Extension URLs explicitly denied unsandboxing in the current session.
    denied_unsandbox_extensions: HashSet<String>,

    fetch_hosts_trusted_by_user: HashSet<String>,
    fetch_hosts_denied_by_user: HashSet<String>,
    embed_hosts_trusted_by_user: HashSet<String>,
    embed_hosts_denied_by_user: HashSet<String>,

    session_allowed_exact: HashSet<SecurityCapability>,
    session_denied_exact: HashSet<SecurityCapability>,
    once_allowed: HashSet<SecurityCapability>,

    record_audio: TriState,
    record_video: TriState,
    read_clipboard: TriState,
    notify: TriState,
    geolocate: TriState,
}

impl Default for SecurityPolicy {
    fn default() -> Self {
        Self::new(false)
    }
}

impl SecurityPolicy {
    /// Create a new `SecurityPolicy`. Set `is_embedded = true` in embed mode (blocks untrusted
    /// project extensions without prompting, matching `web/security-manager.js:210-212`).
    pub fn new(is_embedded: bool) -> Self {
        Self {
            is_embedded,
            generation: 0,
            extensions_trusted_by_user: HashSet::new(),
            unsandboxed_urls: HashSet::new(),
            project_approved_extensions: HashSet::new(),
            builtin_extensions: HashSet::new(),
            denied_extensions: HashSet::new(),
            denied_unsandbox_extensions: HashSet::new(),
            fetch_hosts_trusted_by_user: HashSet::new(),
            fetch_hosts_denied_by_user: HashSet::new(),
            embed_hosts_trusted_by_user: HashSet::new(),
            embed_hosts_denied_by_user: HashSet::new(),
            session_allowed_exact: HashSet::new(),
            session_denied_exact: HashSet::new(),
            once_allowed: HashSet::new(),
            record_audio: TriState::Unset,
            record_video: TriState::Unset,
            read_clipboard: TriState::Unset,
            notify: TriState::Unset,
            geolocate: TriState::Unset,
        }
    }

    /// Monotonically increasing counter bumped on every [`Self::reset_session`].
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether the policy is running in embedded player mode.
    pub fn is_embedded(&self) -> bool {
        self.is_embedded
    }

    /// Register a built-in extension URL/identifier as unconditionally trusted.
    pub fn register_builtin_extension(&mut self, url_or_id: impl Into<String>) {
        self.builtin_extensions.insert(url_or_id.into());
    }

    /// Returns `true` if `url` is a trusted extension URL (built-in, `extensions.turbowarp.org`,
    /// `http://localhost:8000/`, or explicitly trusted by the user).
    pub fn is_trusted_extension(&self, url: &str) -> bool {
        if url.is_empty() {
            return false;
        }
        TRUSTED_EXTENSION_PREFIXES
            .iter()
            .any(|prefix| url.starts_with(prefix))
            || self.builtin_extensions.contains(url)
            || self.extensions_trusted_by_user.contains(url)
    }

    /// Returns `true` when the user is allowed to toggle unsandboxed execution in the prompt
    /// (`data:` URLs only, matching `web/security-manager.js:218-223`).
    pub fn can_change_unsandboxed(url: &str) -> bool {
        url.starts_with("data:")
    }

    /// Determine the sandbox mode (`Unsandboxed` vs `Iframe`) for an extension URL
    /// (`web/security-manager.js:198-203`).
    pub fn get_sandbox_mode(&self, url: &str) -> SandboxMode {
        if self.is_trusted_extension(url) || self.unsandboxed_urls.contains(url) {
            SandboxMode::Unsandboxed
        } else {
            SandboxMode::Iframe
        }
    }

    /// Mark a custom extension as trusted for this project/session (`web/security-manager.js:183-191`).
    pub fn trust_custom_extension(&mut self, url: &str, unsandboxed: bool) {
        if url.is_empty() {
            return;
        }
        self.denied_extensions.remove(url);
        if unsandboxed {
            self.denied_unsandbox_extensions.remove(url);
            self.extensions_trusted_by_user.insert(url.to_owned());
            self.unsandboxed_urls.insert(url.to_owned());
        } else {
            self.project_approved_extensions.insert(url.to_owned());
        }
    }

    /// Clear extensions approved only for the current project (`web/security-manager.js:193-195`).
    pub fn clear_project_approved_extensions(&mut self) {
        self.project_approved_extensions.clear();
    }

    /// Grant a single-use approval consumed on the next [`Self::evaluate`] call for `capability`.
    pub fn allow_once(&mut self, capability: &SecurityCapability) {
        self.once_allowed.insert(capability.clone());
    }

    /// Remember approval for `capability` for the remainder of the current session.
    pub fn allow_session(&mut self, capability: &SecurityCapability) {
        self.session_denied_exact.remove(capability);
        match capability {
            SecurityCapability::LoadExtension { url } => {
                if !url.is_empty() {
                    self.denied_extensions.remove(url);
                    self.project_approved_extensions.insert(url.clone());
                }
            }
            SecurityCapability::UnsandboxExtension { url } => {
                if !url.is_empty() {
                    self.denied_extensions.remove(url);
                    self.denied_unsandbox_extensions.remove(url);
                    self.extensions_trusted_by_user.insert(url.clone());
                    self.unsandboxed_urls.insert(url.clone());
                }
            }
            SecurityCapability::Fetch { url } => {
                if let Some(parsed) = parse_url(url, FETCHABLE_PROTOCOLS) {
                    if let Some(host) = parsed.host {
                        self.fetch_hosts_denied_by_user.remove(&host);
                        self.fetch_hosts_trusted_by_user.insert(host);
                    } else {
                        self.session_allowed_exact.insert(capability.clone());
                    }
                }
            }
            SecurityCapability::Embed { url } => {
                if let Some(parsed) = parse_url(url, EMBEDDABLE_PROTOCOLS) {
                    if matches!(parsed.scheme.as_str(), "http" | "https") {
                        if let Some(host) = parsed.host {
                            self.embed_hosts_denied_by_user.remove(&host);
                            self.embed_hosts_trusted_by_user.insert(host);
                        }
                    } else {
                        self.session_allowed_exact.insert(capability.clone());
                    }
                }
            }
            SecurityCapability::OpenWindow { .. }
            | SecurityCapability::Redirect { .. }
            | SecurityCapability::Download { .. } => {
                self.session_allowed_exact.insert(capability.clone());
            }
            SecurityCapability::RecordAudio => self.record_audio = TriState::Allowed,
            SecurityCapability::RecordVideo => self.record_video = TriState::Allowed,
            SecurityCapability::ReadClipboard => self.read_clipboard = TriState::Allowed,
            SecurityCapability::Notify => self.notify = TriState::Allowed,
            SecurityCapability::Geolocate => self.geolocate = TriState::Allowed,
        }
    }

    /// Remember denial for `capability` for the remainder of the current session.
    pub fn deny_session(&mut self, capability: &SecurityCapability) {
        self.once_allowed.remove(capability);
        self.session_allowed_exact.remove(capability);
        match capability {
            SecurityCapability::LoadExtension { url } => {
                if !url.is_empty() {
                    self.project_approved_extensions.remove(url);
                    self.denied_extensions.insert(url.clone());
                }
            }
            SecurityCapability::UnsandboxExtension { url } => {
                if !url.is_empty() {
                    self.extensions_trusted_by_user.remove(url);
                    self.unsandboxed_urls.remove(url);
                    self.denied_unsandbox_extensions.insert(url.clone());
                }
            }
            SecurityCapability::Fetch { url } => {
                if let Some(parsed) = parse_url(url, FETCHABLE_PROTOCOLS) {
                    if let Some(host) = parsed.host {
                        self.fetch_hosts_trusted_by_user.remove(&host);
                        self.fetch_hosts_denied_by_user.insert(host);
                    } else {
                        self.session_denied_exact.insert(capability.clone());
                    }
                }
            }
            SecurityCapability::Embed { url } => {
                if let Some(parsed) = parse_url(url, EMBEDDABLE_PROTOCOLS) {
                    if matches!(parsed.scheme.as_str(), "http" | "https") {
                        if let Some(host) = parsed.host {
                            self.embed_hosts_trusted_by_user.remove(&host);
                            self.embed_hosts_denied_by_user.insert(host);
                        }
                    } else {
                        self.session_denied_exact.insert(capability.clone());
                    }
                }
            }
            SecurityCapability::OpenWindow { .. }
            | SecurityCapability::Redirect { .. }
            | SecurityCapability::Download { .. } => {
                self.session_denied_exact.insert(capability.clone());
            }
            SecurityCapability::RecordAudio => self.record_audio = TriState::Denied,
            SecurityCapability::RecordVideo => self.record_video = TriState::Denied,
            SecurityCapability::ReadClipboard => self.read_clipboard = TriState::Denied,
            SecurityCapability::Notify => self.notify = TriState::Denied,
            SecurityCapability::Geolocate => self.geolocate = TriState::Denied,
        }
    }

    /// Clear all per-session permissions (called on `RUNTIME_DISPOSED` / project switch,
    /// matching `web/security-manager.js:108-123`).
    pub fn reset_session(&mut self) {
        self.extensions_trusted_by_user.clear();
        self.unsandboxed_urls.clear();
        self.project_approved_extensions.clear();
        self.denied_extensions.clear();
        self.denied_unsandbox_extensions.clear();
        self.fetch_hosts_trusted_by_user.clear();
        self.fetch_hosts_denied_by_user.clear();
        self.embed_hosts_trusted_by_user.clear();
        self.embed_hosts_denied_by_user.clear();
        self.session_allowed_exact.clear();
        self.session_denied_exact.clear();
        self.once_allowed.clear();
        self.record_audio = TriState::Unset;
        self.record_video = TriState::Unset;
        self.read_clipboard = TriState::Unset;
        self.notify = TriState::Unset;
        self.geolocate = TriState::Unset;
        self.generation += 1;
    }

    /// Built-in always-trusted fetch origins (`web/security-manager.js:95-106`).
    fn is_always_trusted_for_fetching(&self, parsed: &ParsedUrl) -> bool {
        self.is_trusted_extension(&parsed.href)
            || parsed.origin == "https://turbowarp.org"
            || parsed.origin.ends_with(".turbowarp.org")
            || parsed.origin.ends_with(".turbowarp.xyz")
            || parsed.origin == "https://raw.githubusercontent.com"
            || parsed.origin == "https://gist.githubusercontent.com"
            || parsed.origin == "https://api.github.com"
            || parsed.origin == "https://gitlab.com"
            || parsed.origin.ends_with(".srht.site")
            || parsed.origin == "https://api.gamejolt.com"
    }

    /// Evaluate `capability` without mutating one-time allowances.
    pub fn check(&self, capability: &SecurityCapability) -> SecurityDecision {
        self.evaluate_inner(capability, false)
    }

    /// Evaluate `capability`, consuming a matching [`Self::allow_once`] grant if present.
    pub fn evaluate(&mut self, capability: &SecurityCapability) -> SecurityDecision {
        let decision = self.evaluate_inner(capability, false);
        if decision == SecurityDecision::PromptUser && self.once_allowed.remove(capability) {
            return SecurityDecision::Allow;
        }
        decision
    }

    fn evaluate_inner(
        &self,
        capability: &SecurityCapability,
        check_once: bool,
    ) -> SecurityDecision {
        let base = match capability {
            SecurityCapability::LoadExtension { url } => {
                if url.is_empty() {
                    SecurityDecision::Deny
                } else if self.is_trusted_extension(url)
                    || self.project_approved_extensions.contains(url)
                {
                    SecurityDecision::Allow
                } else if self.is_embedded || self.denied_extensions.contains(url) {
                    SecurityDecision::Deny
                } else {
                    SecurityDecision::PromptUser
                }
            }
            SecurityCapability::UnsandboxExtension { url } => {
                if url.is_empty() {
                    SecurityDecision::Deny
                } else if self.is_trusted_extension(url) || self.unsandboxed_urls.contains(url) {
                    SecurityDecision::Allow
                } else if self.is_embedded || self.denied_unsandbox_extensions.contains(url) {
                    SecurityDecision::Deny
                } else {
                    SecurityDecision::PromptUser
                }
            }
            SecurityCapability::Fetch { url } => {
                let Some(parsed) = parse_url(url, FETCHABLE_PROTOCOLS) else {
                    return SecurityDecision::Deny;
                };
                if is_untrusted_path(&parsed.pathname) {
                    SecurityDecision::Deny
                } else if self.is_always_trusted_for_fetching(&parsed) {
                    SecurityDecision::Allow
                } else if let Some(host) = &parsed.host {
                    if self.fetch_hosts_trusted_by_user.contains(host) {
                        SecurityDecision::Allow
                    } else if self.fetch_hosts_denied_by_user.contains(host) {
                        SecurityDecision::Deny
                    } else {
                        SecurityDecision::PromptUser
                    }
                } else if self.session_allowed_exact.contains(capability) {
                    SecurityDecision::Allow
                } else if self.session_denied_exact.contains(capability) {
                    SecurityDecision::Deny
                } else {
                    SecurityDecision::PromptUser
                }
            }
            SecurityCapability::OpenWindow { url } | SecurityCapability::Redirect { url } => {
                if parse_url(url, VISITABLE_PROTOCOLS).is_none() {
                    SecurityDecision::Deny
                } else if self.session_allowed_exact.contains(capability) {
                    SecurityDecision::Allow
                } else if self.session_denied_exact.contains(capability) {
                    SecurityDecision::Deny
                } else {
                    SecurityDecision::PromptUser
                }
            }
            SecurityCapability::Embed { url } => {
                let Some(parsed) = parse_url(url, EMBEDDABLE_PROTOCOLS) else {
                    return SecurityDecision::Deny;
                };
                if is_untrusted_path(&parsed.pathname) {
                    SecurityDecision::Deny
                } else if matches!(parsed.scheme.as_str(), "http" | "https") {
                    if let Some(host) = &parsed.host {
                        if self.embed_hosts_trusted_by_user.contains(host) {
                            SecurityDecision::Allow
                        } else if self.embed_hosts_denied_by_user.contains(host) {
                            SecurityDecision::Deny
                        } else {
                            SecurityDecision::PromptUser
                        }
                    } else {
                        SecurityDecision::Deny
                    }
                } else if self.session_allowed_exact.contains(capability) {
                    SecurityDecision::Allow
                } else if self.session_denied_exact.contains(capability) {
                    SecurityDecision::Deny
                } else {
                    SecurityDecision::PromptUser
                }
            }
            SecurityCapability::Download { url, .. } => {
                if parse_url(url, FETCHABLE_PROTOCOLS).is_none() {
                    SecurityDecision::Deny
                } else if self.session_allowed_exact.contains(capability) {
                    SecurityDecision::Allow
                } else if self.session_denied_exact.contains(capability) {
                    SecurityDecision::Deny
                } else {
                    SecurityDecision::PromptUser
                }
            }
            SecurityCapability::RecordAudio => match self.record_audio {
                TriState::Allowed => SecurityDecision::Allow,
                TriState::Denied => SecurityDecision::Deny,
                TriState::Unset => SecurityDecision::PromptUser,
            },
            SecurityCapability::RecordVideo => match self.record_video {
                TriState::Allowed => SecurityDecision::Allow,
                TriState::Denied => SecurityDecision::Deny,
                TriState::Unset => SecurityDecision::PromptUser,
            },
            SecurityCapability::ReadClipboard => match self.read_clipboard {
                TriState::Allowed => SecurityDecision::Allow,
                TriState::Denied => SecurityDecision::Deny,
                TriState::Unset => SecurityDecision::PromptUser,
            },
            SecurityCapability::Notify => match self.notify {
                TriState::Allowed => SecurityDecision::Allow,
                TriState::Denied => SecurityDecision::Deny,
                TriState::Unset => SecurityDecision::PromptUser,
            },
            SecurityCapability::Geolocate => match self.geolocate {
                TriState::Allowed => SecurityDecision::Allow,
                TriState::Denied => SecurityDecision::Deny,
                TriState::Unset => SecurityDecision::PromptUser,
            },
        };

        if check_once
            && base == SecurityDecision::PromptUser
            && self.once_allowed.contains(capability)
        {
            return SecurityDecision::Allow;
        }
        base
    }

    /// Inspect `project.json`'s `extensionURLs` map and return all extension URLs that are not
    /// already allowed (matching `web/security-manager.js:368-383`).
    pub fn untrusted_project_extension_urls(&self, project_json: &Value) -> Vec<String> {
        let Some(urls_obj) = project_json.get("extensionURLs").and_then(Value::as_object) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for val in urls_obj.values() {
            let Some(url) = val.as_str() else {
                continue;
            };
            if url.is_empty() || !seen.insert(url) {
                continue;
            }
            if !self.is_trusted_extension(url) && !self.project_approved_extensions.contains(url) {
                out.push(url.to_owned());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn trusted_extension_prefixes_and_builtin_extensions() {
        let mut policy = SecurityPolicy::default();

        let official = SecurityCapability::LoadExtension {
            url: "https://extensions.turbowarp.org/fetch.js".into(),
        };
        assert_eq!(policy.evaluate(&official), SecurityDecision::Allow);
        assert_eq!(
            policy.get_sandbox_mode("https://extensions.turbowarp.org/fetch.js"),
            SandboxMode::Unsandboxed
        );

        let local_dev = SecurityCapability::LoadExtension {
            url: "http://localhost:8000/my-ext.js".into(),
        };
        assert_eq!(policy.evaluate(&local_dev), SecurityDecision::Allow);

        // Other localhost ports are NOT automatically trusted.
        let other_port = SecurityCapability::LoadExtension {
            url: "http://localhost:3000/my-ext.js".into(),
        };
        assert_eq!(policy.evaluate(&other_port), SecurityDecision::PromptUser);
        assert_eq!(
            policy.get_sandbox_mode("http://localhost:3000/my-ext.js"),
            SandboxMode::Iframe
        );

        // Built-in extension explicitly registered is trusted.
        policy.register_builtin_extension("builtin:pen");
        assert_eq!(
            policy.evaluate(&SecurityCapability::LoadExtension {
                url: "builtin:pen".into(),
            }),
            SecurityDecision::Allow
        );
    }

    #[test]
    fn data_urls_prompt_and_support_unsandbox_option() {
        let mut policy = SecurityPolicy::default();
        let data_url = "data:application/javascript,console.log(1)";
        assert!(SecurityPolicy::can_change_unsandboxed(data_url));
        assert!(!SecurityPolicy::can_change_unsandboxed(
            "https://example.com/ext.js"
        ));

        let load_cap = SecurityCapability::LoadExtension {
            url: data_url.into(),
        };
        let unsandbox_cap = SecurityCapability::UnsandboxExtension {
            url: data_url.into(),
        };
        assert_eq!(policy.evaluate(&load_cap), SecurityDecision::PromptUser);
        assert_eq!(
            policy.evaluate(&unsandbox_cap),
            SecurityDecision::PromptUser
        );
        assert_eq!(policy.get_sandbox_mode(data_url), SandboxMode::Iframe);

        // Approving unsandboxing marks it trusted & unsandboxed for the session.
        policy.allow_session(&unsandbox_cap);
        assert_eq!(policy.evaluate(&unsandbox_cap), SecurityDecision::Allow);
        assert_eq!(policy.evaluate(&load_cap), SecurityDecision::Allow);
        assert_eq!(policy.get_sandbox_mode(data_url), SandboxMode::Unsandboxed);

        // Embedded mode denies untrusted extensions outright.
        let mut embedded = SecurityPolicy::new(true);
        assert_eq!(embedded.evaluate(&load_cap), SecurityDecision::Deny);
        assert_eq!(embedded.evaluate(&unsandbox_cap), SecurityDecision::Deny);
    }

    #[test]
    fn fetch_trusted_origins_cdn_cgi_and_host_session_memory() {
        let mut policy = SecurityPolicy::default();

        // Always-trusted origins.
        for url in [
            "https://turbowarp.org/api/info",
            "https://trampoline.turbowarp.org/api/projects/1",
            "https://trampoline.turbowarp.xyz/api/projects/1",
            "https://raw.githubusercontent.com/user/repo/main/a.json",
            "https://gist.githubusercontent.com/user/id/raw",
            "https://api.github.com/repos/a/b",
            "https://gitlab.com/api/v4/projects",
            "https://user.srht.site/data.json",
            "https://api.gamejolt.com/api/game/v1_2/scores/",
        ] {
            assert_eq!(
                policy.evaluate(&SecurityCapability::Fetch { url: url.into() }),
                SecurityDecision::Allow,
                "expected Allow for {url}"
            );
        }

        // Cloudflare /cdn-cgi/ is denied even on turbowarp.org.
        assert_eq!(
            policy.evaluate(&SecurityCapability::Fetch {
                url: "https://turbowarp.org/cdn-cgi/trace".into(),
            }),
            SecurityDecision::Deny
        );
        assert_eq!(
            policy.evaluate(&SecurityCapability::Fetch {
                url: "https://turbowarp.org///CDN-CGI/trace".into(),
            }),
            SecurityDecision::Deny
        );

        // Disallowed protocol.
        assert_eq!(
            policy.evaluate(&SecurityCapability::Fetch {
                url: "javascript:alert(1)".into(),
            }),
            SecurityDecision::Deny
        );

        // Untrusted host prompts, then allow_session remembers the entire host.
        let cap1 = SecurityCapability::Fetch {
            url: "https://example.com/a.json".into(),
        };
        let cap2 = SecurityCapability::Fetch {
            url: "https://example.com/b.json".into(),
        };
        assert_eq!(policy.evaluate(&cap1), SecurityDecision::PromptUser);
        policy.allow_session(&cap1);
        assert_eq!(policy.evaluate(&cap1), SecurityDecision::Allow);
        assert_eq!(policy.evaluate(&cap2), SecurityDecision::Allow);

        // Session reset clears host approvals and bumps generation.
        policy.reset_session();
        assert_eq!(policy.generation(), 1);
        assert_eq!(policy.evaluate(&cap2), SecurityDecision::PromptUser);
    }

    #[test]
    fn allow_once_deny_session_and_media_capabilities() {
        let mut policy = SecurityPolicy::default();

        let open_cap = SecurityCapability::OpenWindow {
            url: "https://example.org/docs".into(),
        };
        assert_eq!(policy.evaluate(&open_cap), SecurityDecision::PromptUser);
        policy.allow_once(&open_cap);
        assert_eq!(policy.evaluate(&open_cap), SecurityDecision::Allow);
        // One-shot allowance is consumed.
        assert_eq!(policy.evaluate(&open_cap), SecurityDecision::PromptUser);

        // Visit rejects javascript:, allows mailto: (prompt).
        assert_eq!(
            policy.evaluate(&SecurityCapability::Redirect {
                url: "javascript:void(0)".into(),
            }),
            SecurityDecision::Deny
        );
        assert_eq!(
            policy.evaluate(&SecurityCapability::OpenWindow {
                url: "mailto:test@example.com".into(),
            }),
            SecurityDecision::PromptUser
        );

        // Embed rejects ws: and /cdn-cgi/, remembers http/https host.
        assert_eq!(
            policy.evaluate(&SecurityCapability::Embed {
                url: "ws://example.com/socket".into(),
            }),
            SecurityDecision::Deny
        );
        let embed_cap = SecurityCapability::Embed {
            url: "https://frame.example.com/a".into(),
        };
        policy.deny_session(&embed_cap);
        assert_eq!(
            policy.evaluate(&SecurityCapability::Embed {
                url: "https://frame.example.com/b".into(),
            }),
            SecurityDecision::Deny
        );

        // Download prompts for valid fetchable URL, denies invalid URL.
        assert_eq!(
            policy.evaluate(&SecurityCapability::Download {
                url: "blob:https://turbowarp.org/1234".into(),
                name: "out.txt".into(),
            }),
            SecurityDecision::PromptUser
        );
        assert_eq!(
            policy.evaluate(&SecurityCapability::Download {
                url: "file:///etc/passwd".into(),
                name: "passwd".into(),
            }),
            SecurityDecision::Deny
        );

        // Device/sensor capabilities.
        for cap in [
            SecurityCapability::RecordAudio,
            SecurityCapability::RecordVideo,
            SecurityCapability::ReadClipboard,
            SecurityCapability::Notify,
            SecurityCapability::Geolocate,
        ] {
            assert_eq!(policy.evaluate(&cap), SecurityDecision::PromptUser);
            policy.allow_session(&cap);
            assert_eq!(policy.evaluate(&cap), SecurityDecision::Allow);
            policy.deny_session(&cap);
            assert_eq!(policy.evaluate(&cap), SecurityDecision::Deny);
        }

        policy.reset_session();
        assert_eq!(
            policy.evaluate(&SecurityCapability::RecordAudio),
            SecurityDecision::PromptUser
        );
    }

    #[test]
    fn untrusted_project_extension_urls_filters_trusted() {
        let mut policy = SecurityPolicy::default();
        policy.trust_custom_extension("https://approved.example/ext.js", false);

        let project = json!({
            "extensionURLs": {
                "a": "https://extensions.turbowarp.org/fetch.js",
                "b": "https://approved.example/ext.js",
                "c": "https://untrusted.example/ext.js",
                "d": "data:text/javascript,alert(1)"
            }
        });

        let untrusted = policy.untrusted_project_extension_urls(&project);
        assert_eq!(untrusted.len(), 2);
        assert!(untrusted.contains(&"https://untrusted.example/ext.js".to_string()));
        assert!(untrusted.contains(&"data:text/javascript,alert(1)".to_string()));
    }

    #[test]
    fn default_port_and_ipv6_url_normalization_and_check_vs_evaluate() {
        let mut policy = SecurityPolicy::default();

        // Explicit default port :443 matches https://turbowarp.org.
        assert_eq!(
            policy.evaluate(&SecurityCapability::Fetch {
                url: "https://turbowarp.org:443/api/test".into(),
            }),
            SecurityDecision::Allow
        );

        // Non-default port on turbowarp.org is NOT auto-trusted.
        assert_eq!(
            policy.evaluate(&SecurityCapability::Fetch {
                url: "https://turbowarp.org:8443/api/test".into(),
            }),
            SecurityDecision::PromptUser
        );

        // IPv6 host approval works across paths on the same host.
        let v6_a = SecurityCapability::Fetch {
            url: "http://[::1]:9000/a".into(),
        };
        let v6_b = SecurityCapability::Fetch {
            url: "http://[::1]:9000/b".into(),
        };
        assert_eq!(policy.evaluate(&v6_a), SecurityDecision::PromptUser);
        policy.allow_session(&v6_a);
        assert_eq!(policy.evaluate(&v6_b), SecurityDecision::Allow);

        // check() does not consume allow_once; evaluate() does.
        let dl = SecurityCapability::Download {
            url: "https://files.example.com/a.txt".into(),
            name: "a.txt".into(),
        };
        policy.allow_once(&dl);
        assert_eq!(policy.check(&dl), SecurityDecision::PromptUser);
        assert_eq!(policy.evaluate(&dl), SecurityDecision::Allow);
        assert_eq!(policy.evaluate(&dl), SecurityDecision::PromptUser);
    }
}
