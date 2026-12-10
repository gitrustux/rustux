// (Rustica: no Kubernetes client; the params are kept for the forms)

/// Protocol params used by WebDAV
#[derive(Debug, Clone)]
pub struct KubeProtocolParams {
    pub namespace: Option<String>,
    pub cluster_url: Option<String>,
    pub username: Option<String>,
    pub client_cert: Option<String>,
    pub client_key: Option<String>,
}

impl KubeProtocolParams {
    pub fn set_default_secret(&mut self, _secret: String) {}

    pub fn password_missing(&self) -> bool {
        false
    }

}
