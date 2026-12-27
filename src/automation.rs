use crate::scheduler::{self, Action, Status};
use std::sync::mpsc;

#[derive(Default)]
pub(crate) struct Automation {
    pub status: Option<Status>,
    pub pending: bool,
    pub error: Option<String>,
    pub last_recovery: Option<String>,
    reply: Option<mpsc::Receiver<anyhow::Result<Status>>>,
}

impl Automation {
    pub(crate) fn start(&mut self, action: Action, ctx: &egui::Context) {
        if self.pending {
            return;
        }
        self.error = None;
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        match std::thread::Builder::new()
            .name("startup-task".into())
            .spawn(move || {
                let _ = tx.send(scheduler::run(action));
                ctx.request_repaint();
            }) {
            Ok(_) => {
                self.pending = true;
                self.reply = Some(rx);
            }
            Err(err) => {
                self.error = Some(format!("Could not start the Task Scheduler check: {err}"))
            }
        }
    }

    pub(crate) fn poll(&mut self) -> Option<bool> {
        let result = match self.reply.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("Task Scheduler worker stopped"))
            }
        };
        self.reply = None;
        self.pending = false;
        match result {
            Ok(status) => {
                let registered = !matches!(status, Status::Missing);
                self.status = Some(status);
                Some(registered)
            }
            Err(err) => {
                log::warn!("Task Scheduler operation failed: {err:#}");
                self.error = Some(format!("{err:#}"));
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_status_check_keeps_last_confirmed_registration() {
        let (tx, rx) = mpsc::channel();
        let mut automation = Automation {
            status: Some(Status::Ready),
            pending: true,
            reply: Some(rx),
            ..Default::default()
        };
        tx.send(Err(anyhow::anyhow!("Access denied"))).unwrap();
        assert_eq!(automation.poll(), None);
        assert!(matches!(automation.status, Some(Status::Ready)));
        assert_eq!(automation.error.as_deref(), Some("Access denied"));
        assert!(!automation.pending);
    }
}
