# termscp on Rustica

termscp 0.19.1 (https://github.com/veeso/termscp, MIT, Christian Visintin),
ported in AP3 (2026-12-10) as Rustica's FTP client in the terminal. Built
with `userspace/build-rust.sh termscp` into `bin/termscp`; `man termscp`.

What was changed from upstream:

- `Cargo.toml`: without keyring, notify-rust, self_update, remotefs-ssh
  (libssh, C), remotefs-aws-s3, remotefs-kube, remotefs-smb,
  remotefs-webdav, and the Windows dependencies; remotefs-ftp with
  `rustls` (pure Rust TLS, as curl's) instead of native-tls; no default
  features.
- `build.rs`: the cfg aliases as upstream; the version details
  (`VERGEN_*`) are fixed values instead of vergen-git2, which builds
  libgit2 (C).
- `src/filetransfer/remotefs_builder.rs`: FTP and FTPS only; any other
  protocol is "not on Rustica yet".
- `src/filetransfer/params/kube.rs`: the Kubernetes parameters stay (for
  the forms) without the client's `Config`.
- `src/system/keys/keyringstorage.rs`: never supported, so bookmarks'
  passwords go to termscp's encrypted file storage.
- `src/system/notifications.rs`: through Rustica's `notify` command.
- `src/system/auto_update.rs`: never updates; rpg updates termscp.
- `src/system/sshkey_storage.rs`, `src/activity_manager.rs`: the SSH key
  storage's trait defined here instead of remotefs-ssh's.
- A few `#[allow(dead_code)]` for what those leave unused.

Next: SFTP and SCP, once libssh2 is ported on mbedTLS (remotefs-ssh with
the `libssh2` backend), and then the forms' other protocols hidden.
