use hio::req::ClientBuilder;
use webpki_root_certs::TLS_SERVER_ROOT_CERTS;

/// Installs the bundled WebPKI root store into a `hio` request client builder.
///
/// Kept in one place so every HTTPS caller (DoH, DHT mirror fetching) trusts the
/// same roots instead of cloning the 147 certificates separately.
#[must_use]
pub fn install_webpki_root_li(mut builder: ClientBuilder) -> ClientBuilder {
  for cert in TLS_SERVER_ROOT_CERTS {
    builder = builder.with_root_cert(cert.as_ref().to_vec());
  }
  builder
}
