//! The one HTTP call the hooks make: POST a JSON body to the local
//! dispatcher, with Python's urlopen semantics (the timeout bounds the
//! connect and each read; a 4xx/5xx is an error).

use std::time::Duration;

/// The builder for every agent that may speak https (OpenRouter, updates,
/// account spend, model downloads, ntfy): certificates checked by the
/// operating system's verifier, so a root the machine trusts - a company's
/// TLS-inspecting firewall, installed in the Windows certificate stores - is
/// trusted here too. ureq's own default is a bundled Mozilla list, which
/// knows nothing of such a root. If the OS verifier cannot be set up, that
/// default is kept, and said once.
pub fn agent_builder() -> ureq::AgentBuilder {
    let b = ureq::AgentBuilder::new();
    #[cfg(feature = "tls")]
    let b = match os_tls() {
        Some(cfg) => b.tls_config(cfg),
        None => b,
    };
    b
}

#[cfg(feature = "tls")]
fn os_tls() -> Option<std::sync::Arc<rustls::ClientConfig>> {
    use rustls_platform_verifier::BuilderVerifierExt;
    use std::sync::{Arc, OnceLock};
    static CFG: OnceLock<Option<Arc<rustls::ClientConfig>>> = OnceLock::new();
    CFG.get_or_init(|| {
        let made = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .and_then(|b| b.with_platform_verifier())
            .map(|b| Arc::new(b.with_no_client_auth()));
        match made {
            Ok(cfg) => Some(cfg),
            Err(e) => {
                eprintln!("imperatorium: the OS certificate verifier is unavailable ({e}); using the bundled roots");
                None
            }
        }
    })
    .clone()
}

pub fn post_json(url: &str, body: &str, timeout: Duration) -> Result<String, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(timeout)
        .timeout_read(timeout)
        .timeout_write(timeout)
        .build();
    let resp = agent
        .post(url)
        .set("Content-Type", "application/json")
        .send_string(body)
        .map_err(|e| e.to_string())?;
    resp.into_string().map_err(|e| e.to_string())
}

/// A timeout from an environment variable in seconds, else `default`.
pub fn env_timeout(name: &str, default: f64) -> Duration {
    let secs = std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s > 0.0)
        .unwrap_or(default);
    Duration::from_secs_f64(secs)
}

/// One request to the dispatcher API (the CLI's `urlopen`): the status and
/// body of any answer, an error status included; `Err` only when nothing
/// answered (refused, timed out). `body` is sent as JSON, which makes it a POST.
/// A header every `call` from this process sends: a host's `imperatorium
/// mcp` names its host token this way, through the tunnel (2026-12-08).
static DEFAULT_HEADER: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();

pub fn set_default_header(name: &str, value: &str) {
    let _ = DEFAULT_HEADER.set((name.to_string(), value.to_string()));
}

pub fn call(url: &str, body: Option<&str>, timeout: Duration) -> Result<(u16, String), String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(timeout)
        .timeout_read(timeout)
        .timeout_write(timeout)
        .build();
    let req = match body {
        Some(_) => agent.post(url),
        None => agent.get(url),
    }
    .set("Content-Type", "application/json");
    let req = match DEFAULT_HEADER.get() {
        Some((k, v)) => req.set(k, v),
        None => req,
    };
    let got = match body {
        Some(b) => req.send_string(b),
        None => req.call(),
    };
    match got {
        Ok(r) => {
            let code = r.status();
            Ok((code, r.into_string().map_err(|e| e.to_string())?))
        }
        Err(ureq::Error::Status(code, r)) => Ok((code, r.into_string().unwrap_or_default())),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(all(test, feature = "tls"))]
mod tests {
    /// The OS verifier is what https uses, not the bundled list: set up once,
    /// the same config each time.
    #[test]
    fn https_is_checked_by_the_operating_systems_verifier() {
        let a = super::os_tls().expect("the OS verifier");
        let b = super::os_tls().unwrap();
        assert!(std::sync::Arc::ptr_eq(&a, &b));
        let shown = format!("{a:?}");
        assert!(shown.contains("verifier: Verifier {"), "{shown}");
        assert!(!shown.contains("WebPkiServerVerifier"), "not the bundled roots: {shown}");
    }
}
