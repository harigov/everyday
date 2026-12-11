//! The assistant domain: settings, threads, turns and memory.
//!
//! What is different here is how little is left in the clear: every other
//! file in this crate denormalises a handful of fields out of the sealed
//! payload so an index can be built on them, and this one denormalises only
//! what the ordering needs -- a conversation id and a timestamp. See `v6` in
//! [`schema`](crate::schema) for the argument.
//!
//! That restraint is worth more on a backend whose database is somebody
//! else's machine than it ever was on a local file. What a hosted Postgres
//! learns from this domain is that a conversation happened, when, and how
//! many turns it took.
//!
//! The three singleton tables -- the settings, the API key, and the chat
//! links -- are the other thing worth knowing about. Each holds exactly one
//! row, pinned by a `CHECK` in the schema rather than by convention here, so
//! a bug that tried to write a second configuration fails at the database
//! instead of leaving two and reading whichever came back first.
//!
//! # Three tables that keep their own `INSERT`
//!
//! [`Conversation`], [`Message`] and [`Memory`] all implement [`Record`], but
//! only so that [`SqlStore::get`] and [`SqlStore::delete_by_id`] can be used
//! for the sites that fit that shape. None of the three can use
//! [`SqlStore::upsert`]: a conversation's write leaves `created_us` alone on
//! conflict, and a message's and a memory's leave every clear column alone
//! and touch only `data` -- both narrower than the generic helper, which
//! always rewrites every column [`Record::columns`] names.

use jatayu_core::agent::changes::{Change, ChangeQuery, MAX_CHANGES_LISTED};
use jatayu_core::agent::topics::MemoryTopic;
use jatayu_core::agent::{AgentSettings, Conversation, Memory, Message, Skill};
use jatayu_core::chat::ChatSettings;
use jatayu_core::error::{Error, Result};
use jatayu_core::id::{
    BlobId, ChangeId, ConversationId, MemoryId, MemoryTopicId, MessageId, SkillId,
};
use jatayu_core::store::agent::{
    AgentStore, ConversationQuery, change_aad, chat_settings_aad, conversation_aad, memory_aad,
    memory_topic_aad, message_aad, secret_aad, settings_aad, skill_aad,
};

use crate::conn::{SqlExt, ToValue, Value};
use crate::record::Record;
use crate::{SqlStore, to_us, vals};

/// A conversation's write: `created_us` is left alone on conflict.
const PUT_CONVERSATION: &str = "INSERT INTO conversations (id, created_us, updated_us, data)
     VALUES (?1, ?2, ?3, ?4)
     ON CONFLICT (id) DO UPDATE SET updated_us = ?3, data = ?4";

/// A message's write: only `data` moves on conflict.
const PUT_MESSAGE: &str = "INSERT INTO messages (id, conversation_id, created_us, data)
     VALUES (?1, ?2, ?3, ?4)
     ON CONFLICT (id) DO UPDATE SET data = ?4";

impl Record for Conversation {
    const TABLE: &'static str = "conversations";

    fn columns(&self) -> Vec<(&'static str, Value)> {
        vec![
            ("created_us", to_us(self.created_at).to_value()),
            ("updated_us", to_us(self.updated_at).to_value()),
        ]
    }
}

impl Record for Message {
    const TABLE: &'static str = "messages";

    fn columns(&self) -> Vec<(&'static str, Value)> {
        vec![
            ("conversation_id", self.conversation_id.to_string().to_value()),
            ("created_us", to_us(self.created_at).to_value()),
        ]
    }
}

impl Record for Memory {
    const TABLE: &'static str = "memories";

    fn columns(&self) -> Vec<(&'static str, Value)> {
        vec![("created_us", to_us(self.created_at).to_value())]
    }
}

impl Record for Skill {
    const TABLE: &'static str = "skills";

    fn columns(&self) -> Vec<(&'static str, Value)> {
        vec![
            ("created_us", to_us(self.created_at).to_value()),
            ("updated_us", to_us(self.updated_at).to_value()),
        ]
    }
}

impl Record for MemoryTopic {
    const TABLE: &'static str = "memory_topics";

    fn columns(&self) -> Vec<(&'static str, Value)> {
        vec![("created_us", to_us(self.created_at).to_value())]
    }
}

impl Record for Change {
    const TABLE: &'static str = "assistant_changes";

    fn columns(&self) -> Vec<(&'static str, Value)> {
        vec![
            ("at_us", to_us(self.at).to_value()),
            ("run_id", self.run_id.map(|r| r.to_string()).to_value()),
        ]
    }
}

impl AgentStore for SqlStore {
    // ---- settings -------------------------------------------------------

    fn settings(&self) -> Result<AgentSettings> {
        // Returned as decoded, `legacy_*` fields and all: a record from
        // before the models were application settings still names them, and
        // `Vault::model_settings` carries them over from here. A sealed
        // payload cannot be migrated in SQL -- a migration step is handed a
        // connection, not the cipher.
        //
        // Never configured is the default, a real answer -- the assistant is
        // off -- so it is returned rather than an `Option` every caller would
        // have to unwrap the same way.
        Ok(self.get_singleton("agent_settings", &settings_aad())?.unwrap_or_default())
    }

    fn put_settings(&self, settings: &AgentSettings) -> Result<()> {
        settings.validate()?;
        self.put_singleton("agent_settings", &settings_aad(), settings)
    }

    // ---- chat links -----------------------------------------------------

    fn chat_settings(&self) -> Result<ChatSettings> {
        // Never configured. No links is a real answer -- the assistant
        // answers nobody -- the same argument `settings` makes for returning
        // the default rather than an `Option`.
        Ok(self.get_singleton("chat_settings", &chat_settings_aad())?.unwrap_or_default())
    }

    fn put_chat_settings(&self, settings: &ChatSettings) -> Result<()> {
        // Validated here as well as in `Vault::save_chat_settings`, as
        // `put_settings` does: a link that gets this far unchecked is stored
        // for the next unlock to trip over, in a row nothing else can read
        // around.
        settings.validate()?;
        self.put_singleton("chat_settings", &chat_settings_aad(), settings)
    }

    // ---- the credential -------------------------------------------------

    fn put_secret(&self, key: &str) -> Result<()> {
        if key.trim().is_empty() {
            return Err(Error::Invalid("an API key cannot be blank".into()));
        }
        // Sealed as a bare JSON string under its own associated data, so it
        // cannot be swapped with the settings row by anyone editing the
        // database.
        self.put_singleton("agent_secret", &secret_aad(), &key.trim())
    }

    fn secret(&self) -> Result<Option<String>> {
        self.get_singleton("agent_secret", &secret_aad())
    }

    fn delete_secret(&self) -> Result<()> {
        self.write().execute("DELETE FROM agent_secret WHERE id = 1", &[])?;
        Ok(())
    }

    fn has_secret(&self) -> Result<bool> {
        // `SELECT 1` rather than the payload: this is asked every time the
        // settings pane opens and there is no reason to pull a credential
        // across a connection to count it.
        Ok(self.read().query_opt("SELECT 1 FROM agent_secret WHERE id = 1", &[])?.is_some())
    }

    // ---- conversations --------------------------------------------------

    fn list_conversations(&self, query: &ConversationQuery) -> Result<Vec<Conversation>> {
        let mut sql = String::from("SELECT id, data FROM conversations");
        // `chats_only` cannot be pushed into SQL: the pointer that says a
        // thread is a routine's transcript lives inside the sealed payload.
        // So when it is set, only the ordering is pushed down and
        // `ConversationQuery::apply` finishes the filtering, offset and limit
        // once the rows are open -- the same fallback every other query in
        // this crate uses for what an index cannot answer. Otherwise both
        // are pushed down: neither database honours an `OFFSET` without a
        // `LIMIT`, and they spell "no limit" differently -- see
        // `Dialect::limit_offset`.
        if query.chats_only {
            sql.push_str(" ORDER BY updated_us DESC, id DESC");
        } else {
            self.page(&mut sql, "updated_us DESC, id DESC", query.limit, query.offset);
        }

        let rows = self.read().records(&sql, &[])?;
        let all: Vec<Conversation> = self.collect(rows, conversation_aad)?;
        Ok(if query.chats_only { query.apply(all) } else { all })
    }

    fn get_conversation(&self, id: ConversationId) -> Result<Conversation> {
        self.get(id)
    }

    fn put_conversation(&self, c: &Conversation) -> Result<()> {
        // Does not use `SqlStore::upsert`: this leaves `created_us` alone on
        // conflict, which the generic helper cannot express -- it always
        // rewrites every column `Record::columns` names. See the module docs.
        let data = self.seal(&conversation_aad(c.id), c)?;
        self.write().execute(
            PUT_CONVERSATION,
            &vals![c.id.to_string(), to_us(c.created_at), to_us(c.updated_at), data],
        )?;
        Ok(())
    }

    fn delete_conversation(&self, id: ConversationId) -> Result<()> {
        // The messages go with it by foreign key -- but only if the database
        // is enforcing them, which on SQLite is a connection pragma a future
        // refactor could quietly turn off. Deleting them explicitly costs one
        // indexed statement and does not depend on a setting staying put.
        //
        // Memories do not go with it, by their deliberate absence of a key.
        // See `v6` in `schema.rs`.
        let mut conn = self.write();
        let mut tx = conn.begin()?;
        tx.execute("DELETE FROM messages WHERE conversation_id = ?1", &vals![id.to_string()])?;
        tx.execute("DELETE FROM conversations WHERE id = ?1", &vals![id.to_string()])?;
        tx.commit()
    }

    // ---- messages -------------------------------------------------------

    fn list_messages(&self, id: ConversationId) -> Result<Vec<Message>> {
        let rows = self.read().records(
            "SELECT id, data FROM messages
             WHERE conversation_id = ?1
             ORDER BY created_us ASC, id ASC",
            &vals![id.to_string()],
        )?;
        self.collect(rows, message_aad)
    }

    fn append_message(&self, message: &Message) -> Result<()> {
        self.put_message(message)
    }

    fn put_message(&self, m: &Message) -> Result<()> {
        // Does not use `SqlStore::upsert`: only `data` moves on conflict,
        // which is narrower than the generic helper can express. See the
        // module docs.
        let data = self.seal(&message_aad(m.id), m)?;
        self.write().execute(
            PUT_MESSAGE,
            &vals![m.id.to_string(), m.conversation_id.to_string(), to_us(m.created_at), data],
        )?;
        Ok(())
    }

    fn put_messages_touching(
        &self,
        messages: &[Message],
        touched: Option<&Conversation>,
    ) -> Result<()> {
        // Sealed before the writer is taken, which mail's ingest shares: it
        // is held only for the writes, and they cost one commit -- one sync
        // to disk -- however many rows there are.
        let messages: Vec<(&Message, Vec<u8>)> = messages
            .iter()
            .map(|m| Ok((m, self.seal(&message_aad(m.id), m)?)))
            .collect::<Result<_>>()?;
        let touched = match touched {
            Some(c) => Some((c, self.seal(&conversation_aad(c.id), c)?)),
            None => None,
        };
        let mut conn = self.write();
        let mut tx = conn.begin()?;
        for (m, data) in messages {
            tx.execute(
                PUT_MESSAGE,
                &vals![m.id.to_string(), m.conversation_id.to_string(), to_us(m.created_at), data],
            )?;
        }
        if let Some((c, data)) = touched {
            tx.execute(
                PUT_CONVERSATION,
                &vals![c.id.to_string(), to_us(c.created_at), to_us(c.updated_at), data],
            )?;
        }
        tx.commit()
    }

    fn delete_message(&self, id: MessageId) -> Result<()> {
        self.delete_by_id::<Message>(id)?;
        Ok(())
    }

    fn attachment_blob_refs(&self) -> Result<Vec<BlobId>> {
        // One pass over the table rather than the default's one query per
        // conversation. Every row is opened, because which messages carry a
        // picture is written only inside the sealed payload.
        let rows = self.read().records("SELECT id, data FROM messages", &[])?;
        let messages: Vec<Message> = self.collect(rows, message_aad)?;
        Ok(messages.iter().flat_map(|m| m.attachments.iter().map(|a| a.blob)).collect())
    }

    fn count_messages(&self, id: ConversationId) -> Result<u64> {
        let n = self.read().scalar_i64(
            "SELECT COUNT(*) FROM messages WHERE conversation_id = ?1",
            &vals![id.to_string()],
        )?;
        Ok(n.max(0) as u64)
    }

    // ---- memory ---------------------------------------------------------

    fn list_memories(&self) -> Result<Vec<Memory>> {
        let rows = self
            .read()
            .records("SELECT id, data FROM memories ORDER BY created_us ASC, id ASC", &[])?;
        self.collect(rows, memory_aad)
    }

    fn put_memory(&self, m: &Memory) -> Result<()> {
        m.validate()?;
        // Does not use `SqlStore::upsert`, for the same reason `put_message`
        // does not: only `data` moves on conflict.
        let data = self.seal(&memory_aad(m.id), m)?;
        self.write().execute(
            "INSERT INTO memories (id, created_us, data) VALUES (?1, ?2, ?3)
             ON CONFLICT (id) DO UPDATE SET data = ?3",
            &vals![m.id.to_string(), to_us(m.created_at), data],
        )?;
        Ok(())
    }

    fn delete_memory(&self, id: MemoryId) -> Result<()> {
        self.delete_by_id::<Memory>(id)?;
        Ok(())
    }

    // ---- skills -----------------------------------------------------------

    fn list_skills(&self) -> Result<Vec<Skill>> {
        let rows = self.read().records("SELECT id, data FROM skills ORDER BY created_us", &[])?;
        self.collect(rows, skill_aad)
    }

    fn put_skill(&self, skill: &Skill) -> Result<()> {
        // The name, the description and the instructions are all inside
        // `data`. A database that said "Plan a trip" in the clear would be
        // telling somebody what this vault's owner has taught the assistant
        // to do for them, which is exactly the kind of thing this domain
        // exists to keep out of the clear -- see this file's own module
        // docs.
        self.upsert(skill)
    }

    fn delete_skill(&self, id: SkillId) -> Result<()> {
        self.delete_by_id::<Skill>(id)?;
        Ok(())
    }

    // ---- memory topics ----------------------------------------------------

    fn list_memory_topics(&self) -> Result<Vec<MemoryTopic>> {
        // The order the tree is drawn in is sealed (sort order, name), so it
        // is put in Rust rather than in SQL.
        let rows = self.read().records("SELECT id, data FROM memory_topics", &[])?;
        let mut topics: Vec<MemoryTopic> = self.collect(rows, memory_topic_aad)?;
        topics.sort_by(|a, b| {
            a.sort_order
                .cmp(&b.sort_order)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(topics)
    }

    fn put_memory_topic(&self, topic: &MemoryTopic) -> Result<()> {
        topic.validate()?;
        self.upsert(topic)
    }

    fn delete_memory_topic(&self, id: MemoryTopicId) -> Result<()> {
        self.delete_by_id::<MemoryTopic>(id)?;
        Ok(())
    }

    // ---- changes ----------------------------------------------------------

    fn list_changes(&self, query: &ChangeQuery) -> Result<Vec<Change>> {
        let mut sql = String::from("SELECT id, data FROM assistant_changes");
        let mut args: Vec<Value> = Vec::new();
        let mut clauses: Vec<String> = Vec::new();
        if let Some(since) = query.since {
            args.push(to_us(since).to_value());
            clauses.push(format!("at_us >= ?{}", args.len()));
        }
        if let Some(run) = query.run_id {
            args.push(run.to_string().to_value());
            clauses.push(format!("run_id = ?{}", args.len()));
        }
        if !clauses.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&clauses.join(" AND "));
        }
        sql.push_str(" ORDER BY at_us DESC, id DESC");
        let rows = self.read().records(&sql, &args)?;
        let all: Vec<Change> = self.collect(rows, change_aad)?;
        let limit = match query.limit {
            0 => MAX_CHANGES_LISTED,
            n => n.min(MAX_CHANGES_LISTED),
        } as usize;
        Ok(all
            .into_iter()
            .filter(|c| query.area.is_none_or(|a| c.area == a))
            .filter(|c| query.include_undone || c.undone_at.is_none())
            .take(limit)
            .collect())
    }

    fn get_change(&self, id: ChangeId) -> Result<Change> {
        self.get(id)
    }

    fn put_change(&self, change: &Change) -> Result<()> {
        self.upsert(change)
    }

    fn purge_changes(&self, before: jiff::Timestamp) -> Result<u64> {
        self.write()
            .execute("DELETE FROM assistant_changes WHERE at_us < ?1", &vals![to_us(before)])
    }
}
