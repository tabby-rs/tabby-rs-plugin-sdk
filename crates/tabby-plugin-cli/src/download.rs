//! Downloading the registry's packages: `https://` (`http://` on loopback addresses, for a local
//! test server), redirects followed, the proxy of `HTTPS_PROXY`/`HTTP_PROXY` used.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use tabby_plugin_manifest::registry::{EntryVersion, MAX_PACKAGE, download_url};

use crate::package::sha256_hex;

/// How long resolving, connecting, receiving the response and each read may take.
pub const TIMEOUT: Duration = Duration::from_secs(30);

pub struct Downloader {
    agent: ureq::Agent,
}

impl Default for Downloader {
    fn default() -> Self {
        // ring, as the application uses: it builds without CMake, unlike rustls' default aws-lc-rs.
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(Arc::new(provider))
            .build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .timeout_resolve(Some(TIMEOUT))
            .timeout_connect(Some(TIMEOUT))
            .timeout_recv_response(Some(TIMEOUT))
            .timeout_per_read(Some(TIMEOUT))
            .build()
            .into();
        Downloader { agent }
    }
}

impl Downloader {
    /// The package of `version`, once its size and SHA-256 are those of the registry.
    pub fn package(&self, version: &EntryVersion) -> Result<Vec<u8>> {
        let url = &version.url;
        if !download_url(url) {
            bail!("{url}: only https addresses are allowed");
        }
        let failed = |e: ureq::Error| anyhow!("{url}: {e}");
        let mut response = self.agent.get(url).call().map_err(failed)?;
        let bytes = response.body_mut().with_config().limit(MAX_PACKAGE).read_to_vec().map_err(failed)?;
        verify(version, &bytes)?;
        Ok(bytes)
    }
}

/// Fails unless `bytes` have the size and SHA-256 of `version`.
pub fn verify(version: &EntryVersion, bytes: &[u8]) -> Result<()> {
    if bytes.len() as u64 != version.size {
        bail!("{}: the package has {} bytes, the registry says size = {}", version.url, bytes.len(), version.size);
    }
    let actual = sha256_hex(bytes);
    if actual != version.sha256 {
        bail!("{}: the package's SHA-256 is {actual}, the registry says sha256 = {}", version.url, version.sha256);
    }
    Ok(())
}
