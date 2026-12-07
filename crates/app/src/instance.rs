//! One app per session. The first copy owns [`APP_BUS_NAME`]; a later copy asks it to show its
//! window and exits. The collector's `ShowApp()` (the panel widget's "Open Kounter") uses the
//! same name to raise a running app instead of starting another.

use futures_channel::mpsc;
use kounter_proto::{APP_BUS_NAME, APP_INTERFACE, APP_OBJECT_PATH};
use zbus::fdo::{RequestNameFlags, RequestNameReply};

pub enum Claim {
    /// This is the only copy; `Activate()` calls arrive on `activations`.
    First(Instance),
    /// Another copy was running and has been asked to show itself.
    Shown,
}

pub struct Instance {
    /// Holds the name for as long as the app runs.
    _conn: zbus::Connection,
    activations: mpsc::UnboundedReceiver<()>,
}

impl Instance {
    /// Wait for the next `Activate()` call. Taking `self` whole (not just the receiver) keeps
    /// the connection, and with it the name, alive for as long as someone waits.
    pub async fn activated(&mut self) -> bool {
        use futures_util::StreamExt as _;
        self.activations.next().await.is_some()
    }
}

struct Activator(mpsc::UnboundedSender<()>);

#[zbus::interface(name = "io.github.iamkaf.Kounter.App")]
impl Activator {
    /// Show and raise the window.
    fn activate(&self) {
        let _ = self.0.unbounded_send(());
    }
}

/// Claim the app's bus name, or hand over to the copy that has it.
pub fn claim() -> zbus::Result<Claim> {
    // zbus runs the connection on a thread of its own, so it answers `Activate()` while the
    // app's main thread runs GPUI.
    zbus::block_on(claim_async())
}

async fn claim_async() -> zbus::Result<Claim> {
    let (tx, rx) = mpsc::unbounded();
    let conn = zbus::connection::Builder::session()
        .serve_at(APP_OBJECT_PATH, Activator(tx))
        .build()
        .await?;
    let reply = conn
        .request_name_with_flags(APP_BUS_NAME, RequestNameFlags::DO_NOT_QUEUE)
        .await;
    match reply {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            Ok(Claim::First(Instance {
                _conn: conn,
                activations: rx,
            }))
        }
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken) => {
            conn.call_method(
                Some(APP_BUS_NAME),
                APP_OBJECT_PATH,
                Some(APP_INTERFACE),
                "Activate",
                &(),
            )
            .await?;
            Ok(Claim::Shown)
        }
        Err(e) => Err(e),
    }
}
