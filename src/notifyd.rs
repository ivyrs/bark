//! The desktop notification service (`org.freedesktop.Notifications`).

use color_eyre::eyre::Result;
use futures::channel::mpsc::UnboundedSender;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use zbus::{Connection, OwnedVariant, connection, interface};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Urgency {
    Low,
    Normal,
    Critical,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    pub id: u32,
    pub app: String,
    pub summary: String,
    pub body: String,
    pub has_default: bool,
    pub urgency: Urgency,
    pub expire: Expire,
}

/// When a notification asks to expire; `Default` is up to Bark's config.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expire {
    Default,
    Never,
    After(Duration),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Show(Notification),
    Close(u32),
}

/// Why a notification closed, as the spec numbers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseReason {
    Expired = 1,
    Dismissed = 2,
    Closed = 3,
}

fn expire(expire_timeout: i32, urgency: Urgency) -> Expire {
    if urgency == Urgency::Critical {
        return Expire::Never;
    }

    match expire_timeout {
        0 => Expire::Never,
        ms if ms < 0 => Expire::Default,
        ms => Expire::After(Duration::from_millis(u64::from(ms.unsigned_abs()))),
    }
}

/// Actions come as `[key, label, key, label, ...]`.
fn has_default(actions: &[String]) -> bool {
    actions.chunks(2).any(|pair| pair[0] == "default")
}

/// Drops markup tags and decodes the common entities.
fn plain(text: &str) -> String {
    let mut stripped = String::with_capacity(text.len());
    let mut in_tag = false;

    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => stripped.push(c),
            _ => {}
        }
    }

    // `&amp;` last, so `&amp;lt;` stays `&lt;`.
    stripped
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn urgency(byte: Option<u8>) -> Urgency {
    match byte {
        Some(0) => Urgency::Low,
        Some(2) => Urgency::Critical,
        _ => Urgency::Normal,
    }
}

struct Server {
    sender: UnboundedSender<Event>,
    next_id: AtomicU32,
}

// zbus calls these with owned arguments and `&self`; the D-Bus spec fixes
// their shape, so these pedantic lints don't apply.
#[allow(clippy::unused_self, clippy::needless_pass_by_value)]
#[interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".to_owned(), "actions".to_owned()]
    }

    #[allow(clippy::too_many_arguments)] // fixed by the D-Bus spec
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedVariant>,
        expire_timeout: i32,
    ) -> u32 {
        // Icons and images aren't shown yet.
        drop(app_icon);

        let id = if replaces_id == 0 {
            self.next_id.fetch_add(1, Ordering::Relaxed)
        } else {
            replaces_id
        };

        let byte = hints
            .get("urgency")
            .and_then(|value| u8::try_from(value.clone()).ok());
        let urgency = urgency(byte);

        let notification = Notification {
            id,
            app: app_name,
            summary: plain(&summary),
            body: plain(&body),
            has_default: has_default(&actions),
            urgency,
            expire: expire(expire_timeout, urgency),
        };

        if self
            .sender
            .unbounded_send(Event::Show(notification))
            .is_err()
        {
            eprintln!("notification {id} arrived after the toasts went away");
        }

        id
    }

    fn close_notification(&self, id: u32) {
        let _ = self.sender.unbounded_send(Event::Close(id));
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "bark".to_owned(),
            "ivy".to_owned(),
            env!("CARGO_PKG_VERSION").to_owned(),
            "1.2".to_owned(),
        )
    }
}

/// Talks back to the apps that sent notifications.
#[derive(Clone)]
pub struct Daemon {
    connection: Connection,
}

impl Daemon {
    pub async fn closed(&self, id: u32, reason: CloseReason) {
        let body = (id, reason as u32);
        self.emit("NotificationClosed", &body).await;
    }

    pub async fn invoked(&self, id: u32) {
        self.emit("ActionInvoked", &(id, "default")).await;
    }

    async fn emit<B>(&self, signal: &str, body: &B)
    where
        B: zbus::export::serde::Serialize + zbus::DynamicType,
    {
        let sent = self
            .connection
            .emit_signal(None::<&str>, PATH, NAME, signal, body)
            .await;

        if let Err(error) = sent {
            eprintln!("couldn't send {signal}: {error}");
        }
    }
}

/// Claims the notification service. Fails if another daemon holds it.
pub async fn serve(sender: UnboundedSender<Event>) -> Result<Daemon> {
    let server = Server {
        sender,
        next_id: AtomicU32::new(1),
    };

    // Never take the name from a running daemon (noctalia allows
    // replacement, and zbus would otherwise ask for it).
    let connection = connection::Builder::session()
        .name(NAME)
        .replace_existing_names(false)
        .serve_at(PATH, server)
        .build()
        .await?;

    Ok(Daemon { connection })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|&s| s.to_owned()).collect()
    }

    #[test]
    fn minus_one_is_bark_default() {
        assert_eq!(expire(-1, Urgency::Normal), Expire::Default);
    }

    #[test]
    fn explicit_timeout_in_ms() {
        assert_eq!(
            expire(2500, Urgency::Low),
            Expire::After(Duration::from_millis(2500))
        );
    }

    #[test]
    fn zero_never_expires() {
        assert_eq!(expire(0, Urgency::Normal), Expire::Never);
    }

    #[test]
    fn critical_never_expires() {
        assert_eq!(expire(-1, Urgency::Critical), Expire::Never);
        assert_eq!(expire(3000, Urgency::Critical), Expire::Never);
    }

    #[test]
    fn default_action_detected() {
        assert!(has_default(&strings(&["default", "Open", "x", "X"])));
        assert!(!has_default(&strings(&["x", "X"])));
        assert!(!has_default(&strings(&["X", "default"])));
    }

    #[test]
    fn strips_markup_and_entities() {
        assert_eq!(plain("<b>hi</b> &amp; &lt;3"), "hi & <3");
    }

    #[test]
    fn urgency_bytes() {
        assert_eq!(urgency(Some(0)), Urgency::Low);
        assert_eq!(urgency(Some(1)), Urgency::Normal);
        assert_eq!(urgency(None), Urgency::Normal);
        assert_eq!(urgency(Some(2)), Urgency::Critical);
    }
}
