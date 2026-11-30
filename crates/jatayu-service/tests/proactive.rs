//! The assistant's body against a real vault: a contact is recorded as held while
//! reaching out is off, a phone contact goes to the chat in the day's thread
//! and is charged, the daily limit refuses the next one but not a daily
//! conversation, and a reply in the thread settles it.

#[allow(dead_code)]
mod support;

use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use jatayu_core::agent::proactive::{Channel, ContactOutcome, ContactRequest, Floor};
use jatayu_core::{AgentSettings, ChatLinkId, Message};
use jatayu_service::Service;
use jatayu_service::agent::ConfirmAnswer;
use jatayu_service::agent::proactive::contact;
use jatayu_service::chat::{ChatOutlet, FromRun};

#[derive(Default)]
struct FakeOutlet {
    posts: Mutex<Vec<(FromRun, String)>>,
}

impl ChatOutlet for FakeOutlet {
    fn post(&self, from: FromRun, markdown: String) -> BoxFuture<'static, Result<(), String>> {
        self.posts.lock().unwrap().push((from, markdown));
        Box::pin(async { Ok(()) })
    }
    fn confirm(
        &self,
        _from: FromRun,
        _kind: String,
        _subject: String,
        _can_park: bool,
        _site: Option<String>,
    ) -> BoxFuture<'static, ConfirmAnswer> {
        Box::pin(async { ConfirmAnswer::Decline })
    }
    fn ask(
        &self,
        _from: FromRun,
        _question: String,
        _choices: Vec<String>,
    ) -> BoxFuture<'static, Option<String>> {
        Box::pin(async { None })
    }
}

fn request(text: &str, channel: Option<Channel>, floor: Option<Floor>) -> ContactRequest {
    ContactRequest {
        channel,
        text: text.into(),
        spoken: None,
        choices: vec![],
        why_now: "a test asked".into(),
        expects_reply: true,
        about: None,
        floor,
    }
}

fn env(reach_out: bool, max_contacts: u32) -> (Arc<Service>, tempfile::TempDir) {
    let (svc, dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    let mut settings = AgentSettings { enabled: true, ..Default::default() };
    settings.timezone = Some("UTC".into());
    settings.name = "Robin".into();
    settings.dreaming = true;
    settings.reach_out = reach_out;
    settings.max_contacts = max_contacts;
    // These run at whatever time it is: the owner's night (which holds every
    // contact back while nobody has been seen) is not what they are about.
    // Quiet hours that cover no time at all leave no night to be in.
    settings.quiet_hours = jatayu_core::agent::QuietHours {
        enabled: true,
        start: "04:00".into(),
        end: "04:00".into(),
    };
    vault.save_agent_settings(&settings).unwrap();
    (svc, dir)
}

#[tokio::test]
async fn with_reaching_out_off_a_contact_is_held_and_nothing_is_sent() {
    let (svc, _dir) = env(false, 8);
    let vault = svc.get().unwrap();
    let outlet = Arc::new(FakeOutlet::default());
    svc.open_chat_outlet(ChatLinkId::new(), outlet.clone());

    let made = contact::reach(&svc, &vault, request("How did it go?", Some(Channel::Phone), None))
        .await
        .unwrap();
    assert_eq!(made.outcome, ContactOutcome::Held);
    assert!(outlet.posts.lock().unwrap().is_empty(), "nothing leaves while held");

    let book = vault.assistant_book().unwrap();
    assert_eq!(book.contacts.len(), 1);
    assert_eq!(book.contacts[0].outcome, ContactOutcome::Held);
    assert_eq!(book.contacts[0].text, "How did it go?");
    assert_eq!(book.spent.contacts, 0, "a held contact costs nothing");
}

#[tokio::test]
async fn a_phone_contact_goes_to_the_chat_in_todays_thread_and_the_limit_holds() {
    let (svc, _dir) = env(true, 1);
    let vault = svc.get().unwrap();
    let outlet = Arc::new(FakeOutlet::default());
    svc.open_chat_outlet(ChatLinkId::new(), outlet.clone());

    let first = contact::reach(&svc, &vault, request("Morning. One thing today?", None, None))
        .await
        .unwrap();
    assert_eq!(first.channel, Channel::Phone, "no desk, no voice: the phone");
    assert_eq!(first.outcome, ContactOutcome::Sent);

    let book = vault.assistant_book().unwrap();
    let thread = book.thread.clone().expect("the day's thread was made").conversation;
    assert_eq!(book.spent.contacts, 1);
    {
        let posts = outlet.posts.lock().unwrap();
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].0.conversation, Some(thread), "a reply carries on in the thread");
        // A stored name is ignored: the assistant is always Jatayu.
        assert_eq!(posts[0].0.routine, jatayu_core::agent::ASSISTANT_NAME);
        assert!(posts[0].1.contains("One thing today?"));
    }
    let messages = vault.messages(thread).unwrap();
    assert!(messages.iter().any(|m| m.content == "Morning. One thing today?"));

    // Over the day's limit.
    let over = contact::reach(&svc, &vault, request("And another", None, None)).await;
    assert!(over.is_err(), "{over:?}");
    // A daily conversation is not counted.
    let floor =
        contact::reach(&svc, &vault, request("Evening.", None, Some(Floor::End))).await.unwrap();
    assert_eq!(floor.floor, Some(Floor::End));
    assert_eq!(vault.assistant_book().unwrap().spent.contacts, 1);
    assert_eq!(
        vault.assistant_book().unwrap().thread.unwrap().conversation,
        thread,
        "one thread a day"
    );

    // The owner writes back in the thread: the contact is answered.
    vault.save_message(&Message::user(thread, "Finish the proposal")).unwrap();
    contact::settle_replies(&svc, &vault);
    let book = vault.assistant_book().unwrap();
    let c = book.contacts.iter().find(|c| c.id == first.id).unwrap();
    assert_eq!(c.outcome, ContactOutcome::Answered);
    assert_eq!(c.answer.as_deref(), Some("Finish the proposal"));
}
