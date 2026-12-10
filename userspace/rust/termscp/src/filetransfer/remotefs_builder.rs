//! ## builder
//!
//! Remotefs client builder. On Rustica (2026-12-10, AP3) FTP and FTPS only:
//! the other protocols' libraries (libssh for SCP and SFTP, S3, Kubernetes,
//! SMB, WebDAV) are not ported yet, and choosing one says so.

use remotefs::RemoteFs;
use remotefs_ftp::FtpFs;

use super::params::GenericProtocolParams;
use super::{FileTransferProtocol, ProtocolParams};
use crate::system::config_client::ConfigClient;

/// Remotefs builder
pub struct RemoteFsBuilder;

impl RemoteFsBuilder {
    /// Build RemoteFs client from protocol and params.
    pub fn build(
        protocol: FileTransferProtocol,
        params: ProtocolParams,
        _config_client: &ConfigClient,
    ) -> Result<Box<dyn RemoteFs>, String> {
        match (protocol, params) {
            (FileTransferProtocol::Ftp(secure), ProtocolParams::Generic(params)) => {
                Ok(Box::new(Self::ftp_client(params, secure)))
            }
            (FileTransferProtocol::Ftp(_), params) => Err(format!(
                "Invalid parameters for FTP: {params:?}"
            )),
            (protocol, _) => Err(format!(
                "{protocol:?} is not on Rustica yet: FTP and FTPS are (SFTP and SCP come with libssh2)"
            )),
        }
    }

    /// Build ftp client from parameters
    fn ftp_client(params: GenericProtocolParams, secure: bool) -> FtpFs {
        let mut client = FtpFs::new(params.address, params.port).passive_mode();
        if let Some(username) = params.username {
            client = client.username(username);
        }
        if let Some(password) = params.password {
            client = client.password(password);
        }
        if secure {
            client = client.secure();
        }
        client
    }
}
