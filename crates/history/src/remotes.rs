use rusqlite::{OptionalExtension, Row, params};

use crate::{History, HistoryError};

const COLUMNS: &str =
    "name, bucket, region, prefix, endpoint, access_key_id, credential_file, keyring";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub bucket: String,
    pub region: String,
    pub prefix: String,
    pub endpoint: Option<String>,
    pub access_key_id: String,
    pub credential_file: Option<String>,
    pub keyring: bool,
}

impl History {
    pub fn add_remote(&self, remote: &Remote) -> Result<(), HistoryError> {
        let inserted = self.conn.execute(
            "INSERT INTO remotes (name, bucket, region, prefix, endpoint, access_key_id,
                credential_file, keyring)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(name) DO NOTHING",
            params![
                remote.name,
                remote.bucket,
                remote.region,
                remote.prefix,
                remote.endpoint,
                remote.access_key_id,
                remote.credential_file,
                remote.keyring
            ],
        )?;
        if inserted == 0 {
            return Err(HistoryError::RemoteExists(remote.name.clone()));
        }
        Ok(())
    }

    pub fn get_remote(&self, name: &str) -> Result<Option<Remote>, HistoryError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM remotes WHERE name = ?1"),
                [name],
                remote_from_row,
            )
            .optional()?)
    }

    pub fn list_remotes(&self) -> Result<Vec<Remote>, HistoryError> {
        let mut statement = self
            .conn
            .prepare(&format!("SELECT {COLUMNS} FROM remotes ORDER BY name"))?;
        let rows = statement.query_map([], remote_from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn remove_remote(&self, name: &str) -> Result<bool, HistoryError> {
        Ok(self
            .conn
            .execute("DELETE FROM remotes WHERE name = ?1", [name])?
            != 0)
    }
}

fn remote_from_row(row: &Row<'_>) -> rusqlite::Result<Remote> {
    Ok(Remote {
        name: row.get(0)?,
        bucket: row.get(1)?,
        region: row.get(2)?,
        prefix: row.get(3)?,
        endpoint: row.get(4)?,
        access_key_id: row.get(5)?,
        credential_file: row.get(6)?,
        keyring: row.get(7)?,
    })
}
