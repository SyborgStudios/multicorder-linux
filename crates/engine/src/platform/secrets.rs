//! The desktop keyring (`org.freedesktop.secrets`: GNOME Keyring, KWallet, KeePassXC …), spoken
//! directly over D-Bus. Secrets travel in the "plain" session mode, like `secret-tool` does when
//! no encryption is negotiated: the session bus is a local socket of the same user.

use super::block_on;
use anyhow::{anyhow, bail, Context, Result};
use futures_util::StreamExt;
use std::collections::HashMap;
use std::time::Duration;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::Connection;

const SERVICE: &str = "org.freedesktop.secrets";
const PATH: &str = "/org/freedesktop/secrets";
const DEFAULT_COLLECTION: &str = "/org/freedesktop/secrets/aliases/default";
/// How long the keyring's own "unlock" dialog may stay open
const PROMPT_TIMEOUT: Duration = Duration::from_secs(120);

/// (session, parameters, value, content type)
type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

fn attributes(name: &str) -> HashMap<&str, &str> {
    HashMap::from([("application", "multicorder"), ("name", name)])
}

async fn open_session(conn: &Connection) -> Result<OwnedObjectPath> {
    let reply = conn
        .call_method(Some(SERVICE), PATH, Some("org.freedesktop.Secret.Service"), "OpenSession", &("plain", Value::from("")))
        .await
        .context("keyring")?;
    let (_, session): (OwnedValue, OwnedObjectPath) = reply.body().deserialize()?;
    Ok(session)
}

/// Run a keyring prompt (unlock, create) and wait until the user answered it.
async fn prompt(conn: &Connection, path: &ObjectPath<'_>) -> Result<()> {
    if path.as_str() == "/" {
        return Ok(());
    }
    let proxy = zbus::Proxy::new(conn, SERVICE, path.clone(), "org.freedesktop.Secret.Prompt").await?;
    let mut done = proxy.receive_signal("Completed").await?;
    proxy.call_method("Prompt", &("",)).await?;
    let msg = tokio::time::timeout(PROMPT_TIMEOUT, done.next()).await.map_err(|_| anyhow!("keyring prompt timed out"))?;
    let msg = msg.ok_or_else(|| anyhow!("keyring prompt closed"))?;
    let (dismissed, _): (bool, OwnedValue) = msg.body().deserialize()?;
    if dismissed {
        bail!("keyring stayed locked");
    }
    Ok(())
}

async fn search(conn: &Connection, name: &str) -> Result<Vec<OwnedObjectPath>> {
    let reply = conn
        .call_method(Some(SERVICE), PATH, Some("org.freedesktop.Secret.Service"), "SearchItems", &(attributes(name),))
        .await
        .context("keyring")?;
    let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = reply.body().deserialize()?;
    if !unlocked.is_empty() || locked.is_empty() {
        return Ok(unlocked);
    }
    let reply = conn.call_method(Some(SERVICE), PATH, Some("org.freedesktop.Secret.Service"), "Unlock", &(locked.clone(),)).await?;
    let (mut now_unlocked, prompt_path): (Vec<OwnedObjectPath>, OwnedObjectPath) = reply.body().deserialize()?;
    if prompt_path.as_str() != "/" {
        prompt(conn, &prompt_path).await?;
        now_unlocked = locked;
    }
    Ok(now_unlocked)
}

/// The secret stored under `name`; `Ok(None)` if there is none.
pub fn lookup(name: &str) -> Result<Option<String>> {
    block_on(async {
        let conn = Connection::session().await?;
        let Some(item) = search(&conn, name).await?.into_iter().next() else { return Ok(None) };
        let session = open_session(&conn).await?;
        let reply = conn.call_method(Some(SERVICE), item.as_str(), Some("org.freedesktop.Secret.Item"), "GetSecret", &(session,)).await?;
        let (secret,): (Secret,) = reply.body().deserialize()?;
        Ok(Some(String::from_utf8_lossy(&secret.2).into_owned()))
    })
}

/// Store `value` under `name`, replacing what was there.
pub fn store(name: &str, label: &str, value: &str) -> Result<()> {
    block_on(async {
        let conn = Connection::session().await?;
        let session = open_session(&conn).await?;
        let mut properties: HashMap<&str, Value<'_>> = HashMap::new();
        properties.insert("org.freedesktop.Secret.Item.Label", Value::from(label));
        properties.insert("org.freedesktop.Secret.Item.Attributes", Value::from(attributes(name)));
        let secret = (session, Vec::<u8>::new(), value.as_bytes().to_vec(), "text/plain; charset=utf8");
        let reply = conn
            .call_method(Some(SERVICE), DEFAULT_COLLECTION, Some("org.freedesktop.Secret.Collection"), "CreateItem", &(properties, secret, true))
            .await
            .context("keyring")?;
        let (_, prompt_path): (OwnedObjectPath, OwnedObjectPath) = reply.body().deserialize()?;
        prompt(&conn, &prompt_path).await
    })
}

/// Remove the secret stored under `name`, if any.
pub fn delete(name: &str) -> Result<()> {
    block_on(async {
        let conn = Connection::session().await?;
        for item in search(&conn, name).await? {
            let reply = conn.call_method(Some(SERVICE), item.as_str(), Some("org.freedesktop.Secret.Item"), "Delete", &()).await?;
            let (prompt_path,): (OwnedObjectPath,) = reply.body().deserialize()?;
            prompt(&conn, &prompt_path).await?;
        }
        Ok(())
    })
}
