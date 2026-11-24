use std::{collections::HashMap, time::Duration};

use zbus::zvariant::Value;

const NOTIFICATIONS_DEST: &str = "org.freedesktop.Notifications";
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";
const NOTIFICATIONS_IFACE: &str = "org.freedesktop.Notifications";
const NOTIFY_TIMEOUT: Duration = Duration::from_secs(2);

/// Sends a concise native desktop notification via the standard freedesktop
/// Notifications D-Bus interface. Fails gracefully when no session bus or
/// notification daemon is running.
pub async fn send(summary: &str, body: &str) {
    let _ = tokio::time::timeout(NOTIFY_TIMEOUT, send_inner(summary, body)).await;
}

async fn send_inner(summary: &str, body: &str) -> zbus::Result<()> {
    let conn = zbus::Connection::session().await?;
    let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
    hints.insert("desktop-entry", Value::from("miiru"));
    let actions: Vec<&str> = Vec::new();

    conn.call_method(
        Some(NOTIFICATIONS_DEST),
        NOTIFICATIONS_PATH,
        Some(NOTIFICATIONS_IFACE),
        "Notify",
        &(
            "Miiru",
            0u32,
            "miiru",
            summary,
            body,
            actions,
            hints,
            4000i32,
        ),
    )
    .await?;
    Ok(())
}
