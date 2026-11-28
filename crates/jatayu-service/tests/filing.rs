//! Filing (`jatayu_service::filing`), end to end: a task saved through the
//! `save_task` command is put under a project by a fake decision server on
//! loopback; an answer that is not sure enough leaves it; the person's answer
//! to a new goal or area makes it and files the record there; and
//! `suggest_goal_area` names the area the model picks.
//!
//! The fake answers TypeSafe's shape (see `tests/mailfollowup.rs`, whose fake
//! this is cut down from) and is told what to pick by a closure over the
//! request, so each test says in its own words what the model thinks.

#[allow(dead_code)]
mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use jatayu_core::TaskId;
use jatayu_core::filing::{AreaSuggestion, FiledInto, FilingMark, FilingOutcome, NewParent};
use jatayu_core::llm::{DecisionApi, DecisionConfig, ModelSettings, ModelSlot};
use jatayu_core::purpose::{Area, Purpose};
use jatayu_core::store::purpose::GoalQuery;
use jatayu_core::task::{Project, Task};
use jatayu_service::Service;
use jatayu_service::ctx::Ctx;
use jatayu_service::filing::FilingRef;
use serde_json::{Value, json};

/// What the fake picks, given the request it was sent, and how sure it says
/// it is.
type Pick = Box<dyn Fn(&Value) -> (String, f64) + Send + Sync>;

struct FakeDecisions {
    url: String,
    seen: Arc<Mutex<Vec<Value>>>,
    _shutdown: tokio::sync::watch::Sender<bool>,
}

impl FakeDecisions {
    fn seen(&self) -> Vec<Value> {
        self.seen.lock().unwrap().clone()
    }
}

/// The names of the options a request offers.
fn offered(body: &Value) -> Vec<String> {
    body["questions"]["category"]["criteria"]
        .as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default()
}

/// The offered option that starts with `prefix`, or a name nobody offered.
fn starting(body: &Value, prefix: &str) -> String {
    offered(body).into_iter().find(|n| n.starts_with(prefix)).unwrap_or_else(|| "?".into())
}

async fn fake_decisions(pick: Pick) -> FakeDecisions {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, mut rx) = tokio::sync::watch::channel(false);
    let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
    let seen_task = seen.clone();
    let pick = Arc::new(pick);
    tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                r = listener.accept() => r,
                _ = rx.changed() => break,
            };
            let Ok((mut socket, _)) = accepted else { break };
            let (seen, pick) = (seen_task.clone(), pick.clone());
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut raw = Vec::new();
                let mut buf = vec![0u8; 16 * 1024];
                let body = loop {
                    let Ok(n) = socket.read(&mut buf).await else { return };
                    if n == 0 {
                        return;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
                        continue;
                    };
                    let head = String::from_utf8_lossy(&raw[..end]).to_string();
                    let len: usize = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse().ok())?
                        })
                        .unwrap_or(0);
                    while raw.len() < end + 4 + len {
                        let Ok(n) = socket.read(&mut buf).await else { return };
                        if n == 0 {
                            break;
                        }
                        raw.extend_from_slice(&buf[..n]);
                    }
                    break raw[end + 4..].to_vec();
                };
                let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let (choice, confidence) = pick(&body);
                seen.lock().unwrap().push(body);
                let payload = json!({
                    "model": "jev-latest",
                    "answers": {
                        "category": { "type": "choice", "choice": choice, "confidence": confidence },
                    },
                    "usage": { "input_tokens": 100, "output_tokens": 10 },
                })
                .to_string();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.flush().await;
            });
        }
    });
    FakeDecisions { url: format!("http://127.0.0.1:{port}/v1/systemone"), seen, _shutdown: tx }
}

/// A vault whose decision model is the fake, keyed.
fn env(url: &str) -> (Arc<Service>, tempfile::TempDir) {
    let (svc, dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    let models = ModelSettings {
        decision: Some(DecisionConfig {
            api: DecisionApi::TypeSafe,
            url: Some(url.to_string()),
            model: DecisionApi::TypeSafe.default_model().into(),
        }),
        ..ModelSettings::default()
    };
    vault.save_model_settings(&models).unwrap();
    vault.set_model_key(ModelSlot::Decision, "ds-key").unwrap();
    (svc, dir)
}

async fn save_task(svc: &Arc<Service>, task: &Task) {
    svc.call(Ctx::local(), "save_task", json!({ "task": task })).await.unwrap();
}

/// The task as stored, once `ready` holds -- the filing is spawned, so it
/// lands a moment after `save_task` answers.
async fn task_when(svc: &Arc<Service>, id: TaskId, ready: impl Fn(&Task) -> bool) -> Task {
    let vault = svc.get().unwrap();
    for _ in 0..100 {
        let task = vault.task(id).unwrap();
        if ready(&task) {
            return task;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the task was never filed: {:?}", vault.task(id).unwrap().filed);
}

fn outcome(mark: &Option<FilingMark>) -> &FilingOutcome {
    &mark.as_ref().expect("a filing mark").outcome
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_task_is_put_in_the_project_the_model_picks() {
    let fake = fake_decisions(Box::new(|b| (starting(b, "Project: Taxes"), 0.9))).await;
    let (svc, _dir) = env(&fake.url);
    let vault = svc.get().unwrap();
    let taxes = Project::new("Taxes");
    vault.save_project(&taxes).unwrap();
    vault.save_project(&Project::new("Garden")).unwrap();

    let mut task = Task::new("Find the 1099s");
    task.notes = "for the accountant".into();
    save_task(&svc, &task).await;
    let filed = task_when(&svc, task.id, |t| t.filed.is_some()).await;

    assert_eq!(filed.project_id, Some(taxes.id));
    match outcome(&filed.filed) {
        FilingOutcome::Filed { into: FiledInto::Project { id }, confidence } => {
            assert_eq!(*id, taxes.id);
            assert_eq!(*confidence, Some(0.9));
        }
        other => panic!("filed as {other:?}"),
    }

    // The question carried the task and offered the person's own records.
    let seen = fake.seen();
    assert_eq!(seen.len(), 1, "asked once: {seen:?}");
    assert_eq!(seen[0]["state"]["title"], "Find the 1099s");
    assert_eq!(seen[0]["state"]["notes"], "for the accountant");
    let options = offered(&seen[0]);
    for wanted in
        ["Project: Taxes", "Project: Garden", "A new project", "A new goal", "None of these"]
    {
        assert!(options.iter().any(|o| o == wanted), "{wanted} offered in {options:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn saving_a_task_again_does_not_ask_again() {
    let fake = fake_decisions(Box::new(|b| (starting(b, "Project: Taxes"), 0.9))).await;
    let (svc, _dir) = env(&fake.url);
    svc.get().unwrap().save_project(&Project::new("Taxes")).unwrap();
    let task = Task::new("Find the 1099s");
    save_task(&svc, &task).await;
    save_task(&svc, &task).await;
    let filed = task_when(&svc, task.id, |t| t.filed.is_some()).await;
    // Saving what the person has now: the mark is there, so nothing is asked.
    save_task(&svc, &filed).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(fake.seen().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_under_the_bar_leaves_the_task_in_the_inbox() {
    let fake = fake_decisions(Box::new(|b| (starting(b, "Project: Taxes"), 0.3))).await;
    let (svc, _dir) = env(&fake.url);
    svc.get().unwrap().save_project(&Project::new("Taxes")).unwrap();
    let task = Task::new("Find the 1099s");
    save_task(&svc, &task).await;
    let left = task_when(&svc, task.id, |t| t.filed.is_some()).await;
    assert_eq!(left.project_id, None);
    assert_eq!(left.purpose, None);
    assert_eq!(outcome(&left.filed), &FilingOutcome::Left);
}

#[tokio::test(flavor = "multi_thread")]
async fn none_of_these_and_a_new_project_with_no_small_model_leave_it() {
    let fake = fake_decisions(Box::new(|b| {
        let title = b["state"]["title"].as_str().unwrap_or_default();
        if title.contains("nothing") {
            (starting(b, "None of these"), 0.9)
        } else {
            (starting(b, "A new project"), 0.9)
        }
    }))
    .await;
    let (svc, _dir) = env(&fake.url);
    svc.get().unwrap().save_project(&Project::new("Taxes")).unwrap();
    let nothing = Task::new("nothing fits this");
    let new_project = Task::new("start something big");
    save_task(&svc, &nothing).await;
    save_task(&svc, &new_project).await;
    for id in [nothing.id, new_project.id] {
        let t = task_when(&svc, id, |t| t.filed.is_some()).await;
        assert_eq!(t.project_id, None);
        assert_eq!(outcome(&t.filed), &FilingOutcome::Left);
    }
    assert_eq!(svc.get().unwrap().projects().unwrap().len(), 1, "no project was made");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_with_a_project_or_filing_switched_off_is_not_asked_about() {
    let fake = fake_decisions(Box::new(|b| (starting(b, "Project: Taxes"), 0.9))).await;
    let (svc, _dir) = env(&fake.url);
    let vault = svc.get().unwrap();
    let taxes = Project::new("Taxes");
    vault.save_project(&taxes).unwrap();
    let placed = Task::new("Already placed").in_project(taxes.id);
    save_task(&svc, &placed).await;

    let mut settings = vault.agent_settings().unwrap();
    settings.filing.on = false;
    vault.save_agent_settings(&settings).unwrap();
    let off = Task::new("Filing is off");
    save_task(&svc, &off).await;

    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(fake.seen().is_empty(), "asked: {:?}", fake.seen());
    assert_eq!(vault.task(off.id).unwrap().filed, None);
}

/// A task carrying a mark that asks for something new, as filing leaves one.
fn asking(task: Task, new: NewParent) -> Task {
    let mut task = task;
    task.filed = Some(FilingMark::now(FilingOutcome::Ask { new }));
    task
}

#[tokio::test(flavor = "multi_thread")]
async fn agreeing_to_a_new_goal_makes_it_and_files_the_task_there() {
    let (svc, _dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    let area = Area::new("Health");
    vault.save_area(&area).unwrap();
    let task = asking(
        Task::new("Book a physical"),
        NewParent::Goal { title: "Get a yearly check-up".into(), area_id: area.id },
    );
    save_task(&svc, &task).await;

    svc.call(
        Ctx::local(),
        "answer_filing",
        json!({ "record": { "kind": "task", "id": task.id }, "accept": true }),
    )
    .await
    .unwrap();

    let goals = vault.goals(&GoalQuery::default()).unwrap();
    assert_eq!(goals.len(), 1);
    assert_eq!(goals[0].title, "Get a yearly check-up");
    assert_eq!(goals[0].area_id, area.id);
    let task = vault.task(task.id).unwrap();
    assert_eq!(task.purpose, Some(Purpose::Goal { id: goals[0].id }));
    assert_eq!(
        outcome(&task.filed),
        &FilingOutcome::Filed { into: FiledInto::Goal { id: goals[0].id }, confidence: None }
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn agreeing_to_a_new_area_makes_it_once_even_if_it_exists() {
    let (svc, _dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    vault.save_area(&Area::new("Home")).unwrap();
    let first = asking(Task::new("Plan a retreat"), NewParent::Area { name: "Craft".into() });
    let second = asking(Task::new("Sketch"), NewParent::Area { name: "craft".into() });
    save_task(&svc, &first).await;
    save_task(&svc, &second).await;
    for t in [&first, &second] {
        svc.call(
            Ctx::local(),
            "answer_filing",
            json!({ "record": { "kind": "task", "id": t.id }, "accept": true }),
        )
        .await
        .unwrap();
    }
    let areas = vault.areas().unwrap();
    assert_eq!(areas.len(), 2, "Craft was made once: {areas:?}");
    let craft = areas.iter().find(|a| a.name == "Craft").unwrap();
    assert_ne!(craft.color, areas.iter().find(|a| a.name == "Home").unwrap().color);
    for t in [&first, &second] {
        assert_eq!(vault.task(t.id).unwrap().purpose, Some(Purpose::Area { id: craft.id }));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn saying_no_marks_the_task_declined_and_makes_nothing() {
    let (svc, _dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    let area = Area::new("Health");
    vault.save_area(&area).unwrap();
    let task = asking(
        Task::new("Book a physical"),
        NewParent::Goal { title: "Get a yearly check-up".into(), area_id: area.id },
    );
    save_task(&svc, &task).await;
    svc.call(
        Ctx::local(),
        "answer_filing",
        json!({ "record": { "kind": "task", "id": task.id }, "accept": false }),
    )
    .await
    .unwrap();
    let task = vault.task(task.id).unwrap();
    assert_eq!(outcome(&task.filed), &FilingOutcome::Declined);
    assert_eq!(task.purpose, None);
    assert!(vault.goals(&GoalQuery::default()).unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_waiting_is_refused_and_an_archived_area_is_not_used() {
    let (svc, _dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    let plain = Task::new("Nothing asked");
    save_task(&svc, &plain).await;
    let err = svc
        .call(
            Ctx::local(),
            "answer_filing",
            json!({ "record": { "kind": "task", "id": plain.id }, "accept": true }),
        )
        .await
        .unwrap_err();
    assert!(err.message.contains("nothing is waiting"), "{}", err.message);

    let mut old = Area::new("Old job");
    old.archived = true;
    vault.save_area(&old).unwrap();
    let task = asking(
        Task::new("Tidy up"),
        NewParent::Goal { title: "Hand over".into(), area_id: old.id },
    );
    save_task(&svc, &task).await;
    let err = svc
        .call(
            Ctx::local(),
            "answer_filing",
            json!({ "record": { "kind": "task", "id": task.id }, "accept": true }),
        )
        .await
        .unwrap_err();
    assert!(err.message.contains("archived"), "{}", err.message);
    assert!(vault.goals(&GoalQuery::default()).unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_waiting_on_a_goal_is_filed_by_the_answer() {
    let (svc, _dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    let area = Area::new("Home");
    vault.save_area(&area).unwrap();
    let mut project = Project::new("Loft conversion");
    project.filed = Some(FilingMark::now(FilingOutcome::Ask {
        new: NewParent::Goal { title: "A bigger home".into(), area_id: area.id },
    }));
    vault.save_project(&project).unwrap();

    jatayu_service::filing::answer(&svc, FilingRef::Project { id: project.id }, true)
        .await
        .unwrap();

    let goals = vault.goals(&GoalQuery::default()).unwrap();
    assert_eq!(goals.len(), 1);
    let project = vault.project(project.id).unwrap();
    assert_eq!(project.purpose, Some(Purpose::Goal { id: goals[0].id }));
    assert!(matches!(
        outcome(&project.filed),
        FilingOutcome::Filed { into: FiledInto::Goal { .. }, .. }
    ));
    // Nobody is waiting any more.
    let again =
        jatayu_service::filing::answer(&svc, FilingRef::Project { id: project.id }, true).await;
    assert!(again.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_project_is_filed_under_the_area_the_model_picks() {
    let fake = fake_decisions(Box::new(|b| (starting(b, "Area: Home"), 0.9))).await;
    let (svc, _dir) = env(&fake.url);
    let vault = svc.get().unwrap();
    let home = Area::new("Home");
    vault.save_area(&home).unwrap();
    vault.save_area(&Area::new("Work")).unwrap();

    let project = Project::new("Loft conversion");
    svc.call(Ctx::local(), "save_project", json!({ "project": project })).await.unwrap();
    for _ in 0..100 {
        if vault.project(project.id).unwrap().filed.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let project = vault.project(project.id).unwrap();
    assert_eq!(project.purpose, Some(Purpose::Area { id: home.id }));
    let options = offered(&fake.seen()[0]);
    assert!(
        options.iter().all(|o| !o.starts_with("Project:") && o != "A new project"),
        "{options:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goals_area_is_the_one_the_model_picks() {
    let fake = fake_decisions(Box::new(|b| (starting(b, "Area: Health"), 0.9))).await;
    let (svc, _dir) = env(&fake.url);
    let vault = svc.get().unwrap();
    let health = Area::new("Health");
    vault.save_area(&health).unwrap();
    vault.save_area(&Area::new("Home")).unwrap();

    let got = jatayu_service::filing::suggest_goal_area(&svc, "Lower my A1c".into(), String::new())
        .await
        .unwrap();
    assert_eq!(got, AreaSuggestion::Area { area_id: health.id, confidence: Some(0.9) });
    // Nothing was saved.
    assert!(vault.goals(&GoalQuery::default()).unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goals_area_is_unsure_when_the_model_is_or_nothing_can_answer() {
    let fake = fake_decisions(Box::new(|b| (starting(b, "Area: Health"), 0.2))).await;
    let (svc, _dir) = env(&fake.url);
    let vault = svc.get().unwrap();
    vault.save_area(&Area::new("Health")).unwrap();
    let got =
        jatayu_service::filing::suggest_goal_area(&svc, "Something vague".into(), String::new())
            .await
            .unwrap();
    assert!(matches!(got, AreaSuggestion::Unsure { .. }), "{got:?}");

    // A new area needs the Small model to name it, which is not set up.
    let fake = fake_decisions(Box::new(|b| (starting(b, "A new area"), 0.9))).await;
    let (svc, _dir) = env(&fake.url);
    svc.get().unwrap().save_area(&Area::new("Health")).unwrap();
    let got =
        jatayu_service::filing::suggest_goal_area(&svc, "Learn pottery".into(), String::new())
            .await
            .unwrap();
    match got {
        AreaSuggestion::Unsure { why } => assert!(why.contains("Small model"), "{why}"),
        other => panic!("{other:?}"),
    }

    // No model at all, and filing switched off, each say so.
    let (svc, _dir) = support::vault::service(None);
    let got =
        jatayu_service::filing::suggest_goal_area(&svc, "Learn pottery".into(), String::new())
            .await
            .unwrap();
    match got {
        AreaSuggestion::Unsure { why } => assert!(why.contains("Settings"), "{why}"),
        other => panic!("{other:?}"),
    }
    let vault = svc.get().unwrap();
    let mut settings = vault.agent_settings().unwrap();
    settings.filing.on = false;
    vault.save_agent_settings(&settings).unwrap();
    let got =
        jatayu_service::filing::suggest_goal_area(&svc, "Learn pottery".into(), String::new())
            .await
            .unwrap();
    match got {
        AreaSuggestion::Unsure { why } => assert!(why.contains("switched off"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn agreeing_to_a_goal_in_a_new_area_makes_both_and_files_under_the_goal() {
    let (svc, _dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    vault.save_area(&Area::new("Home")).unwrap();
    let task = asking(
        Task::new("Buy clay"),
        NewParent::GoalInNewArea { title: "Learn pottery".into(), area_name: "Craft".into() },
    );
    save_task(&svc, &task).await;
    svc.call(
        Ctx::local(),
        "answer_filing",
        json!({ "record": { "kind": "task", "id": task.id }, "accept": true }),
    )
    .await
    .unwrap();
    let areas = vault.areas().unwrap();
    let craft = areas.iter().find(|a| a.name == "Craft").expect("the area was made");
    let goals = vault.goals(&GoalQuery::default()).unwrap();
    assert_eq!(goals.len(), 1);
    assert_eq!(goals[0].title, "Learn pottery");
    assert_eq!(goals[0].area_id, craft.id);
    let task = vault.task(task.id).unwrap();
    assert_eq!(task.purpose, Some(Purpose::Goal { id: goals[0].id }));
    assert_eq!(
        outcome(&task.filed),
        &FilingOutcome::Filed { into: FiledInto::Goal { id: goals[0].id }, confidence: None }
    );

    // A second asks for the same, and reuses both.
    let again = asking(
        Task::new("Buy a kiln"),
        NewParent::GoalInNewArea { title: "learn pottery".into(), area_name: "craft".into() },
    );
    save_task(&svc, &again).await;
    svc.call(
        Ctx::local(),
        "answer_filing",
        json!({ "record": { "kind": "task", "id": again.id }, "accept": true }),
    )
    .await
    .unwrap();
    assert_eq!(vault.areas().unwrap().len(), 2);
    assert_eq!(vault.goals(&GoalQuery::default()).unwrap().len(), 1);
}
