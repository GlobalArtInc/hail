use hail_proto::profile::{Srtp, Transport};
use rusqlite::{Connection, params};

use crate::accounts::error::ManualError;
use crate::accounts::input::{Fields, ManualAccountInput};
use crate::error::StoreError;
use crate::store::Store;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stored {
    pub(crate) id: String,
    pub(crate) fields: Fields,
}

pub(crate) struct Loaded {
    pub(crate) accounts: Vec<Stored>,
    pub(crate) unreadable: usize,
}

#[derive(Clone)]
pub(crate) struct Repo {
    store: Store,
}

struct Row {
    id: String,
    label: String,
    display_name: Option<String>,
    username: String,
    auth_user: Option<String>,
    domain: String,
    port: Option<i64>,
    transport: String,
    srtp: String,
}

fn transport_name(transport: Transport) -> &'static str {
    match transport {
        Transport::Auto => "auto",
        Transport::Udp => "udp",
        Transport::Tcp => "tcp",
        Transport::Tls => "tls",
    }
}

fn transport_of(name: &str) -> Option<Transport> {
    match name {
        "auto" => Some(Transport::Auto),
        "udp" => Some(Transport::Udp),
        "tcp" => Some(Transport::Tcp),
        "tls" => Some(Transport::Tls),
        _ => None,
    }
}

fn srtp_name(srtp: Srtp) -> &'static str {
    match srtp {
        Srtp::Off => "off",
        Srtp::Optional => "optional",
        Srtp::Required => "required",
    }
}

fn srtp_of(name: &str) -> Option<Srtp> {
    match name {
        "off" => Some(Srtp::Off),
        "optional" => Some(Srtp::Optional),
        "required" => Some(Srtp::Required),
        _ => None,
    }
}

impl Row {
    fn into_stored(self) -> Option<Stored> {
        let input = ManualAccountInput {
            label: Some(self.label),
            display_name: self.display_name,
            username: self.username,
            auth_user: self.auth_user,
            domain: self.domain,
            port: match self.port {
                Some(port) => Some(u16::try_from(port).ok()?),
                None => None,
            },
            transport: transport_of(&self.transport)?,
            srtp: srtp_of(&self.srtp)?,
            password: None,
        };
        let fields = input.validate().ok()?.fields;
        Some(Stored {
            id: self.id,
            fields,
        })
    }
}

fn write(conn: &Connection, sql: &str, stored: &Stored) -> Result<usize, StoreError> {
    let fields = &stored.fields;
    Ok(conn.execute(
        sql,
        params![
            stored.id,
            fields.label,
            fields.display_name,
            fields.username,
            fields.auth_user,
            fields.domain,
            fields.port.map(i64::from),
            transport_name(fields.transport),
            srtp_name(fields.srtp),
        ],
    )?)
}

impl Repo {
    pub(crate) fn new(store: Store) -> Repo {
        Repo { store }
    }

    pub(crate) async fn load(&self) -> Result<Loaded, ManualError> {
        let rows = self
            .store
            .call(|conn| {
                let mut statement = conn.prepare(
                    "SELECT id, label, display_name, username, auth_user, domain, port, \
                     transport, srtp FROM manual_account ORDER BY seq",
                )?;
                let rows = statement
                    .query_map([], |row| {
                        Ok(Row {
                            id: row.get(0)?,
                            label: row.get(1)?,
                            display_name: row.get(2)?,
                            username: row.get(3)?,
                            auth_user: row.get(4)?,
                            domain: row.get(5)?,
                            port: row.get(6)?,
                            transport: row.get(7)?,
                            srtp: row.get(8)?,
                        })
                    })?
                    .collect::<Result<Vec<Row>, _>>()?;
                Ok(rows)
            })
            .await?;
        let total = rows.len();
        let accounts: Vec<Stored> = rows.into_iter().filter_map(Row::into_stored).collect();
        Ok(Loaded {
            unreadable: total - accounts.len(),
            accounts,
        })
    }

    pub(crate) async fn insert(&self, stored: &Stored) -> Result<(), ManualError> {
        let stored = stored.clone();
        self.store
            .call(move |conn| {
                write(
                    conn,
                    "INSERT INTO manual_account (id, label, display_name, username, auth_user, \
                     domain, port, transport, srtp) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    &stored,
                )
                .map(|_| ())
            })
            .await?;
        Ok(())
    }

    pub(crate) async fn update(&self, stored: &Stored) -> Result<bool, ManualError> {
        let stored = stored.clone();
        let changed = self
            .store
            .call(move |conn| {
                write(
                    conn,
                    "UPDATE manual_account SET label = ?2, display_name = ?3, username = ?4, \
                     auth_user = ?5, domain = ?6, port = ?7, transport = ?8, srtp = ?9 \
                     WHERE id = ?1",
                    &stored,
                )
            })
            .await?;
        Ok(changed > 0)
    }

    pub(crate) async fn delete(&self, id: &str) -> Result<(), ManualError> {
        let id = id.to_owned();
        self.store
            .call(move |conn| {
                conn.execute("DELETE FROM manual_account WHERE id = ?1", [&id])?;
                Ok(())
            })
            .await?;
        Ok(())
    }
}
