use zedone_adapters::LocalClientState;
use zedone_storage::client_state::{
    ClientScope, ClientStateError, ClientStateResult, ClientStateStore,
};

use crate::Shell;

impl Shell {
    pub fn database_path(&self) -> std::path::PathBuf {
        if let Some(maintenance) = &self.maintenance {
            return maintenance.database_path().to_path_buf();
        }
        self.credential_path
            .parent()
            .unwrap_or(std::path::Path::new("."))
            .join("zedone.sqlite")
    }

    pub fn client_state_store(&self) -> ClientStateResult<ClientStateStore> {
        ClientStateStore::open_for_database(&self.database_path())
    }

    pub fn client_scope(&self, subject: &str) -> ClientStateResult<ClientScope> {
        let installation = self
            .maintenance
            .as_ref()
            .ok_or(ClientStateError::Unavailable)?
            .installation_identity()
            .map_err(|_| ClientStateError::Unavailable)?;
        let channel = zedone_adapters::updates::package_build().channel;
        Ok(ClientScope {
            installation,
            channel,
            subject: subject.to_owned(),
        })
    }

    pub fn local_client_state(&self) -> ClientStateResult<LocalClientState> {
        Ok(LocalClientState::new(
            self.client_state_store()?,
            self.command_client(),
        ))
    }
}
