//! Clearing the Feed out and sorting newsletters again: deleting stories one
//! at a time or a source's worth at once, unfollowing several sources
//! together, and asking the decision model what a few newsletters really are
//! from a sample of their issues. See `docs/plans/feed-usability.md`.
//!
//! # Deleting stories
//!
//! A deleted story is a *tombstone*, as an expired one is: its id, source, key
//! and date stay and everything else goes, so the next refresh, which still
//! lists the article, does not bring it back. A saved story goes too: this is
//! the explicit act, which expiry is not. A newsletter issue's email is left
//! where it is -- the Feed is one view of Mail, and clearing it is not
//! clearing the inbox -- and its key keeps the Newsletters source from
//! turning the same message into a story again. What a story made -- a
//! summary, a transcript, audio -- stays in Files, which outlives its story by
//! design.
//!
//! # Sorting newsletters again
//!
//! `suggest_news_categories` only *suggests*. It reads a sample of a
//! newsletter's newest issues, asks the decision model about each as Mail's
//! own sorting asks about a message ([`crate::mail::sort::classify_message`]:
//! the same question, the same categories, the same gate for the account),
//! and answers with the category most of them were put in and how the votes
//! fell. Nothing is filed and nothing moves: the person reviews and applies
//! it through `mark_not_newsletters`, which moves their mail and takes the
//! source out of the Feed. It needs `Scope::Mail` as that does, because it
//! reads mail.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use futures::StreamExt;
use jatayu_core::account::Account;
use jatayu_core::id::{AccountId, MailMessageId};
use jatayu_core::llm::DecisionAccess;
use jatayu_core::mail::{Category, ContactBook, MailAiFeature, MailSorting, Message};
use jatayu_core::news::{ContentRef, NewsSource, SourceKind};
use jatayu_core::{NewsSourceId, StoryId, Vault};
use serde::{Deserialize, Serialize};

use crate::command;
use crate::ctx::{Ctx, Scope};
use crate::error::{CommandError, CommandResult, codes};
use crate::events::{Change, Kind, Op};
use crate::mail::address::own_mailboxes;
use crate::mail::followup::decision_not_ready;
use crate::mail::sort::classify_message;
use crate::news::newsletters::source_messages;
use crate::service::{Service, blocking};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryIds {
    pub ids: Vec<StoryId>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearStories {
    /// The sources whose stories go. Empty: every source.
    #[serde(default)]
    pub sources: Vec<NewsSourceId>,
    /// Leave the stories the person saved where they are.
    #[serde(default)]
    pub keep_saved: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceIdList {
    pub ids: Vec<NewsSourceId>,
}

/// How many stories went.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletedStories {
    pub deleted: u32,
}

/// One newsletter's issues counted by the category the model put each in.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryVote {
    pub category: Category,
    pub count: u32,
}

/// What the decision model makes of one source from a sample of its issues.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewsCategorySuggestion {
    pub id: NewsSourceId,
    /// The category most of the sampled issues were put in; `None` when
    /// nothing could be asked (not a newsletter, no issues, no answers).
    pub category: Option<Category>,
    /// How many issues were asked about.
    pub sampled: u32,
    /// Every category an issue was put in, most first.
    pub votes: Vec<CategoryVote>,
    /// Why there is no suggestion, in a sentence, when there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// How many of a newsletter's newest issues are asked about.
const SAMPLE: usize = 5;

/// Requests in flight at once on a model at an address. A model on this
/// computer answers one at a time whatever is asked of it, so it is asked one.
const IN_FLIGHT: usize = 4;

const NOT_A_NEWSLETTER: &str = "Only a newsletter can be sorted into Mail's categories.";
const NO_ISSUES: &str = "None of this newsletter's issues is in Mail to ask about.";
const NO_ANSWER: &str = "The decision model gave no answer for this newsletter's issues.";
const GONE: &str = "That source is no longer followed.";

// ---- deleting stories -----------------------------------------------------

/// Delete `ids` on the vault. Answers how many went, and whether any of them
/// was in Up Next, whose entries go with their story and which a list of Up
/// Next has to be told of.
fn delete_now(vault: &Vault, ids: &[StoryId]) -> jatayu_core::Result<(u32, bool)> {
    if ids.is_empty() {
        return Ok((0, false));
    }
    let asked: HashSet<StoryId> = ids.iter().copied().collect();
    let queued = match vault.queue() {
        Ok(queue) => {
            queue.iter().any(|e| matches!(e.what, ContentRef::Story(id) if asked.contains(&id)))
        }
        Err(jatayu_core::Error::Unsupported(_)) => false,
        Err(e) => return Err(e),
    };
    Ok((vault.delete_stories(ids)?, queued))
}

/// What a deletion tells the windows beyond what the command's own change
/// says: that Up Next lost an entry.
fn announce(svc: &Service, deleted: u32, queued: bool) {
    if deleted > 0 && queued {
        svc.events().changed(Change::new(Kind::Queue, Op::Deleted));
    }
}

/// Delete these stories from the Feed: each becomes a tombstone, so a
/// refresh does not bring it back. A newsletter issue's email is left alone.
async fn delete_stories(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: StoryIds,
) -> CommandResult<DeletedStories> {
    let ids = args.ids;
    let (deleted, queued) = svc.on_vault(move |vault| delete_now(vault, &ids)).await?;
    announce(&svc, deleted, queued);
    Ok(DeletedStories { deleted })
}

/// Delete every story of these sources (every source when none are named),
/// as `delete_stories` does each one, keeping saved stories when asked. What
/// is to go is read and deleted in one go on the vault, so a story that
/// arrives in between is neither missed nor deleted unseen.
async fn clear_news_stories(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: ClearStories,
) -> CommandResult<DeletedStories> {
    let ClearStories { sources, keep_saved } = args;
    let (deleted, queued) = svc
        .on_vault(move |vault| {
            let ids = vault.live_story_ids(&sources, keep_saved)?;
            delete_now(vault, &ids)
        })
        .await?;
    announce(&svc, deleted, queued);
    Ok(DeletedStories { deleted })
}

// ---- unfollowing several --------------------------------------------------

/// Unfollow several sources at once, each as `delete_news_source` does.
///
/// The Newsletters source itself is left where it is -- it is where every
/// newsletter nobody follows by hand is found, not one of them -- and so is an
/// id that is already gone. A source that cannot be unfollowed does not stop
/// the others; the first such failure is the answer once the rest are done,
/// unless it is one every source would meet ([`stops_everything`]).
async fn delete_news_sources(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: SourceIdList,
) -> CommandResult<()> {
    let mut seen = HashSet::new();
    let mut first_error: Option<CommandError> = None;
    let mut turned_down = false;
    for id in args.ids.into_iter().filter(|id| seen.insert(*id)) {
        let done = svc
            .on_vault(move |vault| match vault.news_source(id) {
                Ok(NewsSource { kind: SourceKind::Newsletters, .. }) => Ok(None),
                Ok(_) => super::news::unfollow(vault, id).map(Some),
                Err(jatayu_core::Error::NotFound { .. }) => Ok(None),
                Err(e) => Err(e),
            })
            .await;
        match done {
            Ok(Some(found)) => {
                // Forgotten, so that following it again and watching it fail
                // is news again.
                svc.news_recovered(id);
                turned_down |= found;
            }
            Ok(None) => {}
            Err(e) => {
                let stop = [codes::LOCKED, codes::VAULT_IN_USE, codes::UNSUPPORTED]
                    .contains(&e.code.as_str());
                first_error.get_or_insert(e);
                if stop {
                    break;
                }
            }
        }
    }
    // Settings → Feed lists what has been turned down, and it is drawn from
    // the settings record, which this command's own change does not name.
    if turned_down {
        svc.events().changed(Change::new(Kind::Settings, Op::Updated));
    }
    first_error.map_or(Ok(()), Err)
}

// ---- sorting newsletters again --------------------------------------------

/// What a sample of answers comes to: each category the model put an issue
/// in, with how many, most first. `answers` are in the order the issues were
/// asked, newest first; categories with as many votes as each other are
/// ordered by which an issue was first put in, so a tie goes to the newest
/// issue's. Pure.
pub(crate) fn tally(answers: &[Category]) -> Vec<CategoryVote> {
    let mut votes: Vec<CategoryVote> = Vec::new();
    for answer in answers {
        match votes.iter_mut().find(|v| v.category == *answer) {
            Some(vote) => vote.count += 1,
            None => votes.push(CategoryVote { category: *answer, count: 1 }),
        }
    }
    // Stable, and `votes` is in the order each category was first seen.
    votes.sort_by_key(|v| std::cmp::Reverse(v.count));
    votes
}

/// The suggestion for one newsletter from the categories its sampled issues
/// were put in, newest first, of the `asked` issues asked about. With no
/// answers there is nothing to suggest, and `reason` is why. Pure.
fn suggestion(
    id: NewsSourceId,
    asked: u32,
    answers: &[Category],
    why_not: &str,
) -> NewsCategorySuggestion {
    let votes = tally(answers);
    match votes.first() {
        Some(top) => NewsCategorySuggestion {
            id,
            category: Some(top.category),
            sampled: asked,
            votes,
            reason: None,
        },
        None => NewsCategorySuggestion {
            id,
            category: None,
            sampled: asked,
            votes,
            reason: Some(why_not.to_string()),
        },
    }
}

/// A suggestion that says why there is none, with nothing asked.
fn none(id: NewsSourceId, reason: &str) -> NewsCategorySuggestion {
    suggestion(id, 0, &[], reason)
}

/// One source asked about, as it was found.
enum Slot {
    /// Settled without asking.
    Done(NewsCategorySuggestion),
    /// A newsletter of one sender's, with the issues to sample.
    Mail { id: NewsSourceId, messages: Vec<Message> },
}

/// Everything read from the vault before anything is asked.
struct Plan {
    slots: Vec<Slot>,
    decision: DecisionAccess,
    sorting: MailSorting,
    contacts: ContactBook,
    accounts: HashMap<AccountId, Account>,
}

fn no_decision_model(e: jatayu_core::Error) -> CommandError {
    let why = match e {
        jatayu_core::Error::Invalid(why) => why,
        other => other.to_string(),
    };
    CommandError::new(codes::INVALID, format!("Sorting newsletters needs a decision model: {why}"))
}

/// First letter capitalised, for a refusal that is a clause.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// One slot for each source asked about, in the order asked and each once:
/// settled where it needs no model -- not a newsletter, or no longer there --
/// and for a newsletter of one sender's, waiting for its issues. With the
/// newsletters, for their issues to be found.
fn sort_out(vault: &Vault, ids: &[NewsSourceId]) -> CommandResult<(Vec<Slot>, Vec<NewsSource>)> {
    let mut seen = HashSet::new();
    let mut slots = Vec::new();
    let mut mail: Vec<NewsSource> = Vec::new();
    for id in ids.iter().copied().filter(|id| seen.insert(*id)) {
        match vault.news_source(id) {
            Ok(source) if matches!(source.kind, SourceKind::Mail { .. }) => {
                slots.push(Slot::Mail { id, messages: Vec::new() });
                mail.push(source);
            }
            Ok(_) => slots.push(Slot::Done(none(id, NOT_A_NEWSLETTER))),
            Err(jatayu_core::Error::NotFound { .. }) => slots.push(Slot::Done(none(id, GONE))),
            Err(e) => return Err(e.into()),
        }
    }
    Ok((slots, mail))
}

fn plan(svc: &Arc<Service>, vault: &Arc<Vault>, ids: &[NewsSourceId]) -> CommandResult<Plan> {
    let decision = vault.decision_access().map_err(no_decision_model)?;
    let (mut slots, mail) = sort_out(vault, ids)?;
    // The newest issues each newsletter's stories point at -- or, for one
    // whose stories were all cleaned up, what Mail still has of its sender.
    let mut found = source_messages(svc, vault, &mail, SAMPLE)?;
    for slot in &mut slots {
        if let Slot::Mail { id, messages } = slot {
            *messages = found.remove(id).unwrap_or_default();
        }
    }
    let accounts = vault.accounts()?.into_iter().map(|a| (a.id, a)).collect();
    Ok(Plan {
        slots,
        decision,
        sorting: vault.mail_sorting()?,
        contacts: vault.mail_contacts().unwrap_or_default(),
        accounts,
    })
}

/// One issue's answer: the source it is of, and the category the model put it
/// in with how sure it was, if it answered.
type Answered = (NewsSourceId, CommandResult<Option<(Category, Option<f64>)>>);

type Pending = Pin<Box<dyn Future<Output = Answered> + Send>>;

/// Ask the decision model, issue by issue, what a sample of each newsletter's
/// newest issues are, and suggest the category most of them were put in.
///
/// Anything that is not a newsletter of one sender's gets a sentence saying so
/// and nothing is asked. For one that is, up to [`SAMPLE`] of its newest
/// issues are asked about -- the issues whose account allows Mail sorting by
/// the models, on a model that is ready -- and a newsletter that cannot be
/// asked about has a sentence saying why. A failure of the model is the
/// command's, unless some answers came in.
async fn suggest_news_categories(
    svc: Arc<Service>,
    ctx: Ctx,
    args: SourceIdList,
) -> CommandResult<Vec<NewsCategorySuggestion>> {
    // It reads mail, as `mark_not_newsletters` does to move it.
    ctx.require(Scope::Mail)?;
    let vault = svc.require_unlocked()?;
    let planned = {
        let (svc, vault, ids) = (svc.clone(), vault.clone(), args.ids);
        blocking(move || plan(&svc, &vault, &ids)).await?
    };
    let Plan { slots, decision, sorting, contacts, accounts } = planned;

    // What can be asked, and why the rest cannot.
    let not_ready = decision_not_ready(&decision);
    let mut asks: Vec<(NewsSourceId, MailMessageId, AccountId)> = Vec::new();
    let mut why_not: HashMap<NewsSourceId, String> = HashMap::new();
    for slot in &slots {
        let Slot::Mail { id, messages } = slot else { continue };
        if messages.is_empty() {
            why_not.insert(*id, NO_ISSUES.into());
            continue;
        }
        if let Some(why) = &not_ready {
            why_not.insert(*id, why.clone());
            continue;
        }
        let before = asks.len();
        let mut refusal: Option<String> = None;
        for message in messages {
            let Some(account) = accounts.get(&message.account_id) else {
                refusal.get_or_insert_with(|| {
                    "The account this newsletter arrives in is gone.".into()
                });
                continue;
            };
            match decision.mail_allowed(account, MailAiFeature::Categorize) {
                Ok(()) => asks.push((*id, message.id, account.id)),
                Err(r) => {
                    refusal.get_or_insert_with(|| {
                        format!(
                            "Mail sorting by the models is not allowed for this newsletter's account. {}",
                            sentence(&r.message(account, MailAiFeature::Categorize))
                        )
                    });
                }
            }
        }
        if asks.len() == before
            && let Some(refusal) = refusal
        {
            why_not.insert(*id, refusal);
        }
    }

    // Asked in order, newest first, and kept in that order.
    let own: HashMap<AccountId, Arc<HashSet<String>>> =
        accounts.iter().map(|(id, a)| (*id, Arc::new(own_mailboxes(a)))).collect();
    let (decision, sorting, contacts) = (Arc::new(decision), Arc::new(sorting), Arc::new(contacts));
    let mut asked: HashMap<NewsSourceId, u32> = HashMap::new();
    let pending: Vec<Pending> = asks
        .into_iter()
        .map(|(source, message, account)| {
            *asked.entry(source).or_default() += 1;
            let (vault, decision, sorting, contacts) =
                (vault.clone(), decision.clone(), sorting.clone(), contacts.clone());
            let own = own.get(&account).cloned().unwrap_or_default();
            Box::pin(async move {
                let answer =
                    classify_message(&vault, &decision, &sorting, &own, &contacts, message).await;
                (source, answer)
            }) as Pending
        })
        .collect();
    let in_flight = if decision.config.is_local() { 1 } else { IN_FLIGHT };
    let results: Vec<Answered> = futures::stream::iter(pending).buffered(in_flight).collect().await;

    let mut answers: HashMap<NewsSourceId, Vec<Category>> = HashMap::new();
    let mut first_error: Option<CommandError> = None;
    for (source, result) in results {
        match result {
            Ok(Some((category, _))) => answers.entry(source).or_default().push(category),
            Ok(None) => {}
            Err(e) => {
                first_error.get_or_insert(e);
            }
        }
    }
    // The model itself failing, and nothing else answering, is the command's
    // failure; a few answers among failures are still answers.
    if answers.is_empty()
        && let Some(e) = first_error
    {
        return Err(e);
    }

    Ok(slots
        .into_iter()
        .map(|slot| match slot {
            Slot::Done(done) => done,
            Slot::Mail { id, .. } => {
                let got = answers.get(&id).map(Vec::as_slice).unwrap_or_default();
                let asked = asked.get(&id).copied().unwrap_or(0);
                let reason = why_not.get(&id).map_or(NO_ANSWER, String::as_str);
                suggestion(id, asked, got, reason)
            }
        })
        .collect())
}

pub static COMMANDS: &[crate::command::Command] = &[
    command! {
        name: "delete_stories", scope: News, effect: Destructive,
        change: Story / Deleted,
        ids: |a: &StoryIds| a.ids.iter().map(|id| id.to_string()).collect(),
        args: StoryIds, returns: "DeletedStories",
        signature: &[("ids", "StoryId[]", true)],
        run: delete_stories,
    },
    command! {
        name: "clear_news_stories", scope: News, effect: Destructive,
        change: Story / Deleted,
        args: ClearStories, returns: "DeletedStories",
        signature: &[("sources", "NewsSourceId[]", false), ("keepSaved", "boolean", false)],
        run: clear_news_stories,
    },
    command! {
        name: "delete_news_sources", scope: News, effect: Destructive,
        change: NewsSource / Deleted,
        ids: |a: &SourceIdList| a.ids.iter().map(|id| id.to_string()).collect(),
        args: SourceIdList, returns: "void",
        signature: &[("ids", "NewsSourceId[]", true)],
        run: delete_news_sources,
    },
    command! {
        name: "suggest_news_categories", scope: News, effect: Read,
        args: SourceIdList, returns: "NewsCategorySuggestion[]",
        signature: &[("ids", "NewsSourceId[]", true)],
        run: suggest_news_categories,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::EventSink;
    use jatayu_core::QueuePlace;
    use jatayu_core::news::{QueueEntry, Story};
    use jiff::Timestamp;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Collector {
        changes: Mutex<Vec<Change>>,
    }

    impl EventSink for Collector {
        fn changed(&self, change: Change) {
            self.changes.lock().unwrap().push(change);
        }
    }

    impl Collector {
        fn take(&self) -> Vec<(Kind, Op)> {
            std::mem::take(&mut *self.changes.lock().unwrap())
                .into_iter()
                .map(|c| (c.kind, c.op))
                .collect()
        }
    }

    fn world() -> (Arc<Service>, Arc<Vault>, Arc<Collector>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let vault = jatayu_vault::create(
            dir.path(),
            jatayu_core::VaultConfig {
                password: Some("correct horse battery staple".into()),
                kdf: jatayu_core::crypto::KdfParams::insecure_fast(),
                ..Default::default()
            },
        )
        .unwrap();
        let svc = Arc::new(Service::new());
        let vault = svc.set(vault);
        let events = Arc::new(Collector::default());
        svc.set_events(events.clone());
        (svc, vault, events, dir)
    }

    fn follow(vault: &Vault, title: &str, kind: SourceKind) -> NewsSource {
        let source = NewsSource::new(kind, title);
        vault.save_news_source(&source).unwrap();
        source
    }

    fn web(vault: &Vault, title: &str) -> NewsSource {
        follow(vault, title, SourceKind::Web { url: format!("https://example.com/{title}.xml") })
    }

    fn story(vault: &Vault, source: &NewsSource, title: &str, saved: bool) -> Story {
        let key = vault.news_key(&format!("{}/{title}", source.id)).unwrap();
        let mut story = Story::new(source.id, key, title, Timestamp::now());
        story.saved = saved;
        vault.insert_stories(&[(story.clone(), None)]).unwrap();
        story
    }

    fn live(vault: &Vault) -> Vec<StoryId> {
        vault.stories(&Default::default()).unwrap().stories.iter().map(|s| s.id).collect()
    }

    #[tokio::test]
    async fn deleting_stories_leaves_tombstones_counts_them_and_tells_up_next() {
        let (svc, vault, events, _dir) = world();
        let source = web(&vault, "Blog");
        let (a, b, c) = (
            story(&vault, &source, "a", false),
            story(&vault, &source, "b", true),
            story(&vault, &source, "c", false),
        );
        vault
            .add_to_queue(QueueEntry::new(ContentRef::Story(a.id), "a", 1), QueuePlace::End)
            .unwrap();
        events.take();

        // A saved one goes, one nobody stored is skipped, and the count is
        // what changed.
        let ids = vec![a.id, b.id, StoryId::new(), a.id];
        let done = delete_stories(svc.clone(), Ctx::local(), StoryIds { ids }).await.unwrap();
        assert_eq!(done.deleted, 2);
        assert_eq!(live(&vault), [c.id]);
        assert!(vault.story(b.id).unwrap().expired, "a tombstone, not a hole");
        assert!(vault.queue().unwrap().is_empty(), "gone from Up Next with it");
        assert!(events.take().contains(&(Kind::Queue, Op::Deleted)));

        // Again: nothing to delete, nothing announced.
        let again =
            delete_stories(svc.clone(), Ctx::local(), StoryIds { ids: vec![a.id] }).await.unwrap();
        assert_eq!(again.deleted, 0);
        assert!(!events.take().contains(&(Kind::Queue, Op::Deleted)));

        // And a refresh that still lists it does not bring it back.
        let revived = Story::new(source.id, a.key.clone(), "a again", Timestamp::now());
        assert!(vault.insert_stories(&[(revived, None)]).unwrap().is_empty());
        let none = delete_stories(svc, Ctx::local(), StoryIds { ids: vec![] }).await.unwrap();
        assert_eq!(none.deleted, 0);
    }

    #[tokio::test]
    async fn clearing_takes_every_source_or_the_ones_named_and_can_keep_what_is_saved() {
        let (svc, vault, _events, _dir) = world();
        let (blog, news) = (web(&vault, "Blog"), web(&vault, "News"));
        let kept = story(&vault, &blog, "saved", true);
        story(&vault, &blog, "one", false);
        story(&vault, &blog, "two", false);
        let other = story(&vault, &news, "other", false);
        let clear = |sources: Vec<NewsSourceId>, keep_saved| {
            clear_news_stories(svc.clone(), Ctx::local(), ClearStories { sources, keep_saved })
        };

        assert_eq!(clear(vec![blog.id], true).await.unwrap().deleted, 2);
        let mut left = live(&vault);
        left.sort();
        let mut want = vec![kept.id, other.id];
        want.sort();
        assert_eq!(left, want, "the saved one and the other source's stay");

        assert_eq!(clear(vec![], false).await.unwrap().deleted, 2, "every source, saved too");
        assert!(live(&vault).is_empty());
        assert_eq!(clear(vec![], false).await.unwrap().deleted, 0);
        // The sources themselves are still followed.
        assert_eq!(vault.news_sources().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn several_sources_are_unfollowed_and_the_newsletters_source_and_strangers_are_not() {
        let (svc, vault, _events, _dir) = world();
        let (a, b, keep) = (web(&vault, "A"), web(&vault, "B"), web(&vault, "Keep"));
        let newsletters = follow(&vault, "Newsletters", SourceKind::Newsletters);
        let found = {
            let mut s = NewsSource::new(
                SourceKind::Mail { sender: "Weekly@Example.com".into(), name: "The Weekly".into() },
                "The Weekly",
            );
            s.found = true;
            vault.save_news_source(&s).unwrap();
            s
        };
        story(&vault, &a, "x", false);
        story(&vault, &keep, "y", false);

        let ids = vec![a.id, b.id, a.id, NewsSourceId::new(), newsletters.id, found.id];
        delete_news_sources(svc.clone(), Ctx::local(), SourceIdList { ids }).await.unwrap();

        let left: Vec<NewsSourceId> = vault.news_sources().unwrap().iter().map(|s| s.id).collect();
        assert!(left.contains(&keep.id) && left.contains(&newsletters.id));
        assert!(!left.contains(&a.id) && !left.contains(&b.id) && !left.contains(&found.id));
        assert_eq!(live(&vault).len(), 1, "A's story went with it");
        // A found newsletter that is unfollowed is turned down, so it does not
        // come back with the next issue.
        let turned: Vec<String> = vault
            .feed_settings()
            .unwrap()
            .not_newsletters
            .iter()
            .map(|n| n.sender.clone())
            .collect();
        assert_eq!(turned, ["weekly@example.com"]);
    }

    #[tokio::test]
    async fn suggesting_needs_a_decision_model_and_says_so() {
        let (svc, vault, _events, _dir) = world();
        let source = follow(
            &vault,
            "Letters",
            SourceKind::Mail { sender: "a@example.com".into(), name: String::new() },
        );
        let e = suggest_news_categories(svc, Ctx::local(), SourceIdList { ids: vec![source.id] })
            .await
            .unwrap_err();
        assert_eq!(e.code, codes::INVALID);
        assert!(
            e.message.starts_with("Sorting newsletters needs a decision model"),
            "{}",
            e.message
        );
        assert!(e.message.contains("Settings"), "{}", e.message);
    }

    #[test]
    fn what_is_not_a_newsletter_of_one_sender_is_told_so_and_a_gone_source_is_not_asked() {
        let (_svc, vault, _events, _dir) = world();
        let blog = web(&vault, "Blog");
        let newsletters = follow(&vault, "Newsletters", SourceKind::Newsletters);
        let letters = follow(
            &vault,
            "Letters",
            SourceKind::Mail { sender: "a@example.com".into(), name: String::new() },
        );
        let gone = NewsSourceId::new();
        let (slots, mail) =
            sort_out(&vault, &[blog.id, newsletters.id, gone, blog.id, letters.id]).unwrap();
        let shown: Vec<(NewsSourceId, Option<&str>)> = slots
            .iter()
            .map(|s| match s {
                Slot::Done(d) => (d.id, d.reason.as_deref()),
                Slot::Mail { id, .. } => (*id, None),
            })
            .collect();
        assert_eq!(
            shown,
            [
                (blog.id, Some(NOT_A_NEWSLETTER)),
                (newsletters.id, Some(NOT_A_NEWSLETTER)),
                (gone, Some(GONE)),
                (letters.id, None),
            ],
            "one each, in the order asked, a source named twice once, only a newsletter waiting"
        );
        assert_eq!(mail.iter().map(|s| s.id).collect::<Vec<_>>(), [letters.id]);
        assert!(slots.iter().all(|s| match s {
            Slot::Done(d) => d.category.is_none() && d.sampled == 0 && d.votes.is_empty(),
            Slot::Mail { .. } => true,
        }));
    }

    #[test]
    fn the_most_voted_category_leads_and_a_tie_goes_to_the_newest_issue() {
        use Category::{Newsletter as N, Notification as R, Promotion as P};
        let votes = |answers: &[Category]| -> Vec<(Category, u32)> {
            tally(answers).iter().map(|v| (v.category, v.count)).collect()
        };
        assert_eq!(votes(&[]), []);
        assert_eq!(votes(&[P]), [(P, 1)]);
        assert_eq!(votes(&[N, P, P, N, P]), [(P, 3), (N, 2)]);
        // Two each: the newest issue (first) was a newsletter.
        assert_eq!(votes(&[N, P, P, N]), [(N, 2), (P, 2)]);
        assert_eq!(votes(&[P, N, N, P]), [(P, 2), (N, 2)]);
        // A smaller group never beats a larger one for being newer.
        assert_eq!(votes(&[R, N, N]), [(N, 2), (R, 1)]);

        let id = NewsSourceId::new();
        let s = suggestion(id, 5, &[N, P, P, N, P], "unused");
        assert_eq!((s.category, s.sampled, s.reason.as_deref()), (Some(P), 5, None));
        assert_eq!(s.votes.iter().map(|v| v.count).collect::<Vec<_>>(), [3, 2]);
        let s = suggestion(id, 3, &[], "Nobody answered.");
        assert_eq!((s.category, s.sampled), (None, 3));
        assert_eq!(s.reason.as_deref(), Some("Nobody answered."));
        assert!(s.votes.is_empty());
    }

    #[test]
    fn a_refusal_clause_becomes_a_sentence() {
        assert_eq!(
            sentence("the assistant has not been told."),
            "The assistant has not been told."
        );
        assert_eq!(sentence(""), "");
    }
}
