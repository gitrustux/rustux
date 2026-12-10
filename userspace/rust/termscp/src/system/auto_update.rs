//! ## Auto update
//!
//! On Rustica (2026-12-10, AP3) termscp is a system package: rpg updates it,
//! so it never updates itself and never looks for a release on GitHub.

/// The status of the update in case of success
#[allow(dead_code)] // (Rustica: no self-update or keyring)
#[derive(Debug, Eq, PartialEq)]
pub enum UpdateStatus {
    /// Termscp is already up to date
    AlreadyUptodate,
    /// The update has been correctly installed
    UpdateInstalled(String),
}

/// Info related to a github release
#[derive(Debug)]
pub struct Release {
    pub version: String,
    pub body: String,
}

/// Why updating failed (always: it is rpg's to do)
#[derive(Debug)]
pub struct UpdateError(pub String);

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UpdateError {}

#[derive(Debug, Default)]
pub struct Update {
    ask_confirm: bool,
    progress: bool,
}

impl Update {
    pub fn show_progress(mut self, opt: bool) -> Self {
        self.progress = opt;
        self
    }

    pub fn ask_confirm(mut self, opt: bool) -> Self {
        self.ask_confirm = opt;
        self
    }

    pub fn upgrade(self) -> Result<UpdateStatus, UpdateError> {
        let _ = (self.ask_confirm, self.progress);
        Err(UpdateError("on Rustica, termscp is updated with the system (rpg)".into()))
    }

    pub fn is_new_version_available() -> Result<Option<Release>, UpdateError> {
        Ok(None)
    }
}
