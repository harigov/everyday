//! The top bar's counts, through the command layer against a real vault:
//! only what is asked for is answered, and the numbers are the vault's.

use std::sync::Arc;

use jatayu_core::model::{local_date_in, system_tz};
use jatayu_core::task::Task;
use jatayu_core::{Area, Goal, Project, Vault};
use jatayu_service::{Ctx, Service};
use jiff::{Span, Timestamp};
use serde_json::{Value, json};

fn service() -> (Arc<Service>, Arc<Vault>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let config = jatayu_core::VaultConfig {
        name: "Test".into(),
        backend: "sqlite".into(),
        settings: Default::default(),
        password: None,
        kdf: Default::default(),
        auto_lock_seconds: 900,
        forget_key_seconds: 0,
    };
    let vault = jatayu_vault::create(dir.path(), config).unwrap();
    let svc = Arc::new(Service::new());
    svc.set(vault);
    let vault = svc.require().unwrap();
    (svc, vault, dir)
}

async fn glance(svc: &Arc<Service>, stats: Value) -> Value {
    svc.call(Ctx::local(), "glance", json!({ "stats": stats })).await.unwrap()
}

#[tokio::test]
async fn glance_counts_what_is_asked_and_nothing_else() {
    let (svc, vault, _dir) = service();
    let today = local_date_in(Timestamp::now(), &system_tz());
    let ahead = |days: i64| today.saturating_add(Span::new().days(days));

    let mut tax = Task::new("File the tax return");
    tax.due_date = Some(ahead(3));
    tax.time_sensitive = true;
    vault.save_task(&tax).unwrap();
    let mut robot = Task::new("Renew the domain");
    robot.due_date = Some(ahead(1));
    robot.time_sensitive = true;
    robot.assignee = jatayu_core::task::Assignee::Assistant;
    vault.save_task(&robot).unwrap();
    let mut late = Task::new("Pay the invoice");
    late.due_date = Some(ahead(-2));
    vault.save_task(&late).unwrap();

    let area = Area::new("Home");
    vault.save_area(&area).unwrap();
    let goal = Goal::new(area.id, "Tidy the house");
    vault.save_goal(&goal).unwrap();
    let project = Project::new("Garage");
    vault.save_project(&project).unwrap();
    let mut filed = Task::new("Sweep");
    filed.project_id = Some(project.id);
    vault.save_task(&filed).unwrap();

    let got = glance(
        &svc,
        json!(["tasksToday", "overdue", "timeSensitive", "inboxTasks", "goalProgress"]),
    )
    .await;
    // The overdue task is on the Today list as well; the future one is not.
    assert_eq!(got["tasksToday"], 1);
    assert_eq!(got["overdue"], 1);
    assert_eq!(got["timeSensitive"]["count"], 1);
    assert_eq!(got["timeSensitive"]["next"]["title"], "File the tax return");
    assert_eq!(got["timeSensitive"]["next"]["dueDate"], ahead(3).to_string());
    assert_eq!(got["inboxTasks"], 3);
    assert_eq!(got["goalProgress"], json!({ "goals": 1, "done": 0, "total": 0 }));
    assert!(got.get("karmaToday").is_none());
    assert!(got.get("unreadMail").is_none());
    assert!(got.get("nextEvent").is_none());

    let none = glance(&svc, json!([])).await;
    assert_eq!(none, json!({}));
}
