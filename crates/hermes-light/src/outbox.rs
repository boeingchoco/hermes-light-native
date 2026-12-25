//! Messages the server has not taken yet, in the order they were sent, and how they outlive a restart.

use crate::composer::LocalFile;
use crate::i18n::{t, ta};
use crate::server::explain;
use hermes_client::api::{Attachment, NewSession, SubmitMode};
use hermes_client::client::Client;
use hermes_client::error::Error;
use hermes_client::model::{AttachmentChip, SessionKey};
use hermes_client::transcript::Mark;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Now,
    Queue,
    /// Stop the running answer first.
    Interrupt,
    /// Into the running answer at its next step.
    Steer,
    /// Cut the running answer short and go on with these words.
    Redirect,
}

impl Mode {
    /// Goes into the running turn instead of starting one. The server does not know these by our id.
    pub fn corrects(self) -> bool {
        matches!(self, Mode::Steer | Mode::Redirect)
    }
}

/// What names a message and what is in it: all that a later try, also after a restart, has to repeat.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Message {
    /// The server takes a message of this name only once.
    pub id: String,
    pub text: String,
    /// What the bubble shows instead: the short form of a long prompt that a command made.
    pub display: Option<String>,
    /// Attachments that are on the server already.
    pub stored: Vec<AttachmentChip>,
    pub mode: Mode,
    /// The turn that [`Mode::Interrupt`] meant when the message was sent. A later one is not its business.
    pub interrupts: Option<String>,
    /// Belongs to a continued goal. The server drops the message when that goal is gone by then.
    pub goal: Option<Value>,
    /// Where words for the running turn were sent.
    pub mark: Mark,
    /// Names of files that ended with an earlier run of the app: they are too large for the settings.
    pub lost: Vec<String>,
}

impl Message {
    pub fn submit_mode(&self) -> SubmitMode {
        match (self.mode, self.interrupts.clone()) {
            (Mode::Interrupt, Some(admission_id)) => SubmitMode::Interrupt { admission_id },
            (Mode::Queue | Mode::Interrupt, _) => SubmitMode::Queue,
            _ => SubmitMode::Now,
        }
    }

    pub fn shown(&self) -> &str {
        self.display.as_deref().unwrap_or(&self.text)
    }

    /// Why a message of an earlier run is still here.
    fn left_behind(&self) -> String {
        match self.lost.as_slice() {
            [] if self.mode.corrects() => t("thread.maybe_sent").into(),
            [] => t("thread.closed_before").into(),
            lost => ta("thread.files_lost", lost.join(", ")),
        }
    }
}

/// A message this window sent and may have to send again.
#[derive(Clone, Default)]
pub struct Outgoing {
    pub message: Message,
    pub files: Vec<LocalFile>,
    /// Files that are on the server, by their place in `files`. Another upload would get another name,
    /// and the server takes a second try only with the same content.
    uploaded: Arc<Mutex<HashMap<usize, Attachment>>>,
    /// The line under the bubble, once it failed.
    pub failed: Option<String>,
}

impl Outgoing {
    pub fn text(text: String, mode: Mode) -> Self {
        let id = uuid::Uuid::new_v4().to_string();
        Self { message: Message { id, text, mode, ..Message::default() }, ..Self::default() }
    }

    /// The same words and files for another chat, where the server has not seen them.
    pub fn moved(self) -> Self {
        let Message { text, display, stored, lost, .. } = self.message;
        let id = uuid::Uuid::new_v4().to_string();
        let message = Message { id, text, display, stored, lost, ..Message::default() };
        let failed = self.failed.unwrap_or_else(|| t("thread.send_failed").into());
        // The files go up again: the place of the first upload can depend on the folder of the old chat.
        Self { message, files: self.files, failed: Some(failed), ..Self::default() }
    }

    pub async fn upload(&self, client: &Client, key: &SessionKey) -> Result<Vec<Attachment>, Error> {
        let mut attachments = Vec::new();
        for chip in &self.message.stored {
            attachments.push(crate::chat::again(client, key, chip).await?);
        }
        for (n, file) in self.files.iter().enumerate() {
            let done = self.uploaded.lock().unwrap().get(&n).cloned();
            let attachment = match done {
                Some(attachment) => attachment,
                None => client.upload(key, &file.name, file.mime, file.bytes.to_vec()).await?,
            };
            // The server moves a picture away when it takes the message, so that one is sent each time.
            if !attachment.image {
                self.uploaded.lock().unwrap().insert(n, attachment.clone());
            }
            attachments.push(attachment);
        }
        Ok(attachments)
    }

    /// The settings cannot bring all of it back.
    pub fn needs_window(&self) -> bool {
        self.to_keep().lost.len() > self.message.lost.len()
    }

    /// The form for the settings. A file is in it only by the place it has on the server.
    fn to_keep(&self) -> Message {
        let mut message = self.message.clone();
        // A picture that is part of its own address is a file like any other.
        message.stored.retain(|chip| !chip.reference.starts_with("data:"));
        let inline = self.message.stored.iter().filter(|chip| chip.reference.starts_with("data:"));
        message.lost.extend(inline.map(|chip| chip.name.clone()));
        let uploaded = self.uploaded.lock().unwrap();
        for (n, file) in self.files.iter().enumerate() {
            match uploaded.get(&n).and_then(|done| done.reference.strip_prefix("@file:")) {
                Some(path) => {
                    let (name, reference) = (file.name.clone(), path.to_owned());
                    message.stored.push(AttachmentChip { name, reference, image: false });
                }
                None => message.lost.push(file.name.clone()),
            }
        }
        message
    }
}

/// Messages of one chat in the settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// The request that makes the chat, until there is one. The server answers a second try with the same chat.
    pub create: Option<NewSession>,
    messages: Vec<Message>,
}

impl Kept {
    pub fn new(create: Option<&NewSession>, outbox: &[Outgoing]) -> Self {
        Self { create: create.cloned(), messages: outbox.iter().map(Outgoing::to_keep).collect() }
    }

    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// As failed messages: nobody knows whether they arrived. Those with an id can be sent again without harm.
    pub fn outbox(self) -> Vec<Outgoing> {
        let failed =
            |message: Message| Outgoing { failed: Some(message.left_behind()), message, ..Outgoing::default() };
        self.messages.into_iter().map(failed).collect()
    }
}

/// Adds messages of another view of the same chat. The same one may be in both, here with its files and there only with
/// their names.
pub fn merge(outbox: &mut Vec<Outgoing>, more: Vec<Outgoing>) {
    for new in more {
        match outbox.iter_mut().find(|old| old.message.id == new.message.id) {
            Some(old) if old.failed.is_none() || old.message.lost.len() < new.message.lost.len() => {}
            Some(old) => *old = new,
            None => outbox.push(new),
        }
    }
}

/// What became of words for the running turn when the server did not say yes.
#[derive(Debug, PartialEq)]
pub enum Refused {
    /// The turn is over or cannot take them: they start a turn of their own.
    TooLate,
    /// Only the answer is missing. A second try could say it twice, so the user decides.
    Unknown,
    /// They never left.
    NotSent,
}

pub fn refused(error: &Error) -> Refused {
    match error {
        Error::ConnectionLost | Error::Timeout | Error::Protocol(_) => Refused::Unknown,
        // The server may have failed after it had handed them over.
        Error::Rpc { reason, .. } if reason == "internal_error" => Refused::Unknown,
        error if error.is_transient() => Refused::NotSent,
        _ => Refused::TooLate,
    }
}

/// The line under a bubble that did not get to the server.
pub fn not_sent(error: &Error) -> String {
    format!("{}: {}", t("thread.send_failed"), explain(error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file(name: &str) -> LocalFile {
        LocalFile { name: name.into(), mime: "text/plain", bytes: Arc::new(vec![1; 64]) }
    }

    #[test]
    fn two_views_of_a_chat_keep_the_files() {
        let mut whole = Outgoing::text("보고서야".into(), Mode::Now);
        whole.files = vec![file("report.pdf")];
        let copy = Kept::new(None, &[whole.clone()]).outbox();
        let other = Outgoing::text("다음".into(), Mode::Queue);
        let sending = |outbox: &[Outgoing]| outbox[0].failed.is_none();

        let mut outbox = vec![whole.clone()];
        merge(&mut outbox, [copy.clone(), vec![other]].concat());
        assert_eq!((outbox.len(), outbox[0].files.len(), sending(&outbox)), (2, 1, true));
        whole.failed = Some("not sent".into());
        let mut outbox = vec![whole.clone()];
        merge(&mut outbox, copy.clone());
        assert_eq!(outbox[0].files.len(), 1, "a copy without the file does not replace it");
        let mut outbox = copy;
        merge(&mut outbox, vec![whole]);
        assert_eq!((outbox.len(), outbox[0].files.len()), (1, 1));
    }

    #[test]
    fn unsent_messages_outlive_a_restart() {
        let mut goal = Outgoing::text("계속".into(), Mode::Interrupt);
        goal.message.interrupts = Some("a1".into());
        goal.message.goal = Some(json!({"id": 1}));
        let create = NewSession { model: Some("m".into()), ..NewSession::new("work") };
        let kept = Kept::new(Some(&create), &[goal.clone(), Outgoing::text("다음".into(), Mode::Queue)]);

        let json = serde_json::to_string(&kept).unwrap();
        let back: Kept = serde_json::from_str(&json).unwrap();
        assert_eq!(back.create, Some(create), "the same request gives the same chat");
        let outbox = back.outbox();
        assert_eq!(outbox[0].message, goal.message);
        assert_eq!(outbox[1].message.text, "다음");
        assert!(outbox.iter().all(|message| message.failed.is_some()));
    }

    #[test]
    fn a_message_moves_to_another_chat_with_its_files() {
        let mut message = Outgoing::text("[IMPORTANT] …".into(), Mode::Interrupt);
        message.message.display = Some("/skill x".into());
        message.message.interrupts = Some("a1".into());
        message.message.goal = Some(json!({"id": 1}));
        let chip = AttachmentChip { name: "report.pdf".into(), image: false, reference: "/up/report.pdf".into() };
        message.message.stored = vec![chip.clone()];
        message.message.lost = vec!["big.zip".into()];
        message.files = vec![file("local.txt")];
        let done = Attachment {
            name: "local.txt".into(),
            mime: "text/plain".into(),
            image: false,
            reference: "@file:attachments/local.txt".into(),
        };
        message.uploaded.lock().unwrap().insert(0, done);

        let moved = message.clone().moved();
        assert_ne!(moved.message.id, message.message.id, "the old name belongs to the old chat");
        assert_eq!((moved.message.shown(), moved.message.mode), ("/skill x", Mode::Now));
        assert_eq!((moved.message.stored, moved.message.lost), (vec![chip], vec!["big.zip".to_owned()]));
        assert_eq!((moved.message.interrupts, moved.message.goal), (None, None));
        assert_eq!((moved.files.len(), moved.failed.is_some()), (1, true));
        assert!(moved.uploaded.lock().unwrap().is_empty(), "the new chat may have another folder");
    }

    #[test]
    fn a_file_is_kept_by_its_place_on_the_server_or_by_name() {
        let mut message = Outgoing::text("봐 줘".into(), Mode::Now);
        message.files = vec![file("on-server.txt"), file("only-here.txt")];
        let done = Attachment {
            name: "on-server.txt".into(),
            mime: "text/plain".into(),
            image: false,
            reference: "@file:/up/on-server.txt".into(),
        };
        message.uploaded.lock().unwrap().insert(0, done);
        let picture = |reference: &str| AttachmentChip { name: "p".into(), image: true, reference: reference.into() };
        message.message.stored = vec![picture("/up/p.png"), picture("data:image/png;base64,AAAA")];

        let kept = message.to_keep();
        let places: Vec<_> = kept.stored.iter().map(|chip| chip.reference.as_str()).collect();
        assert_eq!(places, ["/up/p.png", "/up/on-server.txt"]);
        assert_eq!(kept.lost, ["p", "only-here.txt"]);
        assert!(kept.left_behind().contains("only-here.txt"));
        // Sent again it would lack them, so it is not the same message any more.
        assert_eq!(Kept::new(None, &[message]).outbox()[0].message.lost.len(), 2);
    }

    #[test]
    fn words_for_a_running_turn_are_not_repeated_blindly() {
        let rpc =
            |reason: &str| Error::Rpc { code: 4001, reason: reason.into(), message: String::new(), data: Value::Null };
        assert_eq!(refused(&Error::ConnectionLost), Refused::Unknown);
        assert_eq!(refused(&Error::Timeout), Refused::Unknown);
        assert_eq!(refused(&rpc("internal_error")), Refused::Unknown);
        assert_eq!(refused(&Error::Offline), Refused::NotSent);
        assert_eq!(refused(&rpc("runtime_draining")), Refused::NotSent);
        assert_eq!(refused(&rpc("stale_generation")), Refused::TooLate);
        let lost = Kept::new(None, &[Outgoing::text("더 짧게".into(), Mode::Steer)]).outbox();
        assert_eq!(lost[0].failed.as_deref(), Some(t("thread.maybe_sent")));
    }
}
