//! The directory of people and the system vault, on real files.

use jatayu_core::crypto::KdfParams;
use jatayu_core::id::UserId;
use jatayu_vault::layout::ServerLayout;
use jatayu_vault::system::{CREDENTIAL_NAME, SystemVault};
use jatayu_vault::users::{UserDirectory, UserState};
use jiff::{SignedDuration, Timestamp};

fn directory() -> (tempfile::TempDir, UserDirectory) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = UserDirectory::open(&tmp.path().join("server/users.json")).unwrap();
    (tmp, dir)
}

#[test]
fn an_invitation_is_redeemed_activated_and_spent() {
    let (_tmp, dir) = directory();
    let invite = dir.invite("Asha", "Asha K", 7).unwrap();
    assert_eq!(invite.code.len(), 31);

    let found = dir.redeem(&invite.code).unwrap().expect("a fresh code redeems");
    assert_eq!(found.id, invite.user);
    assert_eq!(found.handle, "asha");
    // Typed in lower case, without the dashes, it is the same code.
    let typed = invite.code.replace('-', "").to_lowercase();
    assert!(dir.redeem(&typed).unwrap().is_some());
    // Redeeming does not spend it.
    assert!(dir.redeem(&invite.code).unwrap().is_some());

    let vault_id = uuid::Uuid::new_v4();
    dir.activate(&invite.user, vault_id).unwrap();
    assert!(dir.redeem(&invite.code).unwrap().is_none(), "activating spent the code");
    let now = dir.by_id(&invite.user).unwrap().unwrap();
    assert_eq!(now.state, UserState::Active);
    assert_eq!(now.vault_id, Some(vault_id));
    assert!(dir.activate(&invite.user, vault_id).is_err(), "it cannot be used twice");
}

#[test]
fn a_wrong_or_empty_code_finds_nobody() {
    let (_tmp, dir) = directory();
    let invite = dir.invite("asha", "", 1).unwrap();
    assert!(dir.redeem("").unwrap().is_none());
    assert!(dir.redeem("-- ").unwrap().is_none());
    assert!(dir.redeem("00000-00000-00000-00000-00000-0").unwrap().is_none());
    let mut off = invite.code.clone();
    let last = if off.ends_with('0') { '1' } else { '0' };
    off.pop();
    off.push(last);
    assert!(dir.redeem(&off).unwrap().is_none());
}

#[test]
fn an_invitation_expires() {
    let (_tmp, dir) = directory();
    let invite = dir.invite("asha", "Asha", 2).unwrap();
    let day = SignedDuration::from_hours(24);
    let soon = Timestamp::now().checked_add(day).unwrap();
    let late = Timestamp::now().checked_add(day * 3).unwrap();
    assert!(dir.redeem_at(&invite.code, soon).unwrap().is_some());
    assert!(dir.redeem_at(&invite.code, late).unwrap().is_none());
    assert!(dir.invite("bo", "", 0).is_err());
    assert!(dir.invite("bo", "", 4000).is_err());
}

#[test]
fn handles_are_unique_and_plain() {
    let (_tmp, dir) = directory();
    dir.invite("Asha", "", 1).unwrap();
    assert!(dir.by_handle("ASHA").unwrap().is_some());
    for bad in ["", "a b", "a/b", "..", "x".repeat(33).as_str()] {
        assert!(dir.invite(bad, "", 1).is_err(), "{bad:?}");
    }
    // Joined, the handle is taken; only invited-and-never-joined is re-invited.
    let first = dir.invite("asha", "", 1).unwrap();
    let second = dir.invite("asha", "", 1).unwrap();
    assert_eq!(first.user, second.user);
    assert!(dir.redeem(&first.code).unwrap().is_none(), "the old code stopped working");
    assert!(dir.redeem(&second.code).unwrap().is_some());
    dir.activate(&second.user, uuid::Uuid::new_v4()).unwrap();
    assert!(dir.invite("Asha", "", 1).is_err());
    assert!(dir.adopt("asha", "", None, false).is_err());
}

#[test]
fn disabling_and_enabling_and_removing() {
    let (_tmp, dir) = directory();
    let me = dir.adopt("hari", "Hari", Some(uuid::Uuid::new_v4()), true).unwrap();
    assert!(me.is_admin);
    assert_eq!(me.state, UserState::Active);

    dir.disable(&me.id).unwrap();
    dir.disable(&me.id).unwrap();
    assert!(matches!(dir.by_id(&me.id).unwrap().unwrap().state, UserState::Disabled { .. }));
    dir.enable(&me.id).unwrap();
    assert_eq!(dir.by_id(&me.id).unwrap().unwrap().state, UserState::Active);

    // Somebody who never joined cannot be "enabled".
    let invited = dir.invite("bo", "", 1).unwrap();
    dir.disable(&invited.user).unwrap();
    assert!(dir.enable(&invited.user).is_err());
    assert!(dir.redeem(&invited.code).unwrap().is_none(), "a switched-off invitation is dead");

    dir.signed_in(&me.id, Timestamp::now()).unwrap();
    assert!(dir.by_id(&me.id).unwrap().unwrap().last_login.is_some());

    dir.remove(&invited.user).unwrap();
    assert!(dir.remove(&invited.user).is_err());
    assert!(dir.by_id(&invited.user).unwrap().is_none());
    assert!(dir.disable(&UserId::new()).is_err());
    assert_eq!(dir.list().unwrap().len(), 1);
}

#[test]
fn the_file_persists_holds_no_code_and_is_private() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("server/users.json");
    let invite = {
        let dir = UserDirectory::open(&path).unwrap();
        dir.invite("asha", "Asha", 1).unwrap()
    };
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains(&invite.code.replace('-', "")), "the code is only ever hashed");
    let again = UserDirectory::open(&path).unwrap();
    assert!(again.redeem(&invite.code).unwrap().is_some());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
    }
    // A damaged file is refused, not replaced by an empty one.
    std::fs::write(&path, "not json").unwrap();
    assert!(UserDirectory::open(&path).is_err());
}

#[test]
fn layout_makes_private_directories() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = ServerLayout::new(tmp.path().join("state"), Some(tmp.path().join("run")));
    let id = UserId::new();
    let user = layout.user_dirs(&id).unwrap();
    for dir in [&user.root, &user.vault, &user.files, &user.backup_cache, &user.scratch] {
        assert!(dir.is_dir(), "{dir:?}");
    }
    assert!(layout.models_dir().is_dir() && layout.server_dir().is_dir());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&user.scratch).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }
    layout.user_dirs(&id).unwrap(); // idempotent
}

#[test]
fn the_system_vault_creates_unlocks_and_exports_its_key() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = ServerLayout::new(tmp.path().join("state"), Some(tmp.path().join("run")));
    let fast = KdfParams::insecure_fast();

    assert!(SystemVault::create_with(&layout, "short", fast).is_err());
    let made = SystemVault::create_with(&layout, "a good admin passphrase", fast).unwrap();
    assert!(made.vault.is_unlocked());
    assert!(SystemVault::create_with(&layout, "a good admin passphrase", fast).is_err());
    drop(made);

    let reopened = SystemVault::open(&layout).unwrap();
    assert!(!reopened.vault.is_unlocked());
    assert!(reopened.unlock("not the passphrase").is_err());
    assert!(reopened.export_key("not the passphrase").is_err());
    let key = reopened.export_key("a good admin passphrase").unwrap();
    reopened.unlock("a good admin passphrase").unwrap();
    assert!(reopened.vault.is_unlocked());
    drop(reopened);

    // The exported key alone opens it, as the machine credential does.
    let creds = tmp.path().join("creds");
    std::fs::create_dir_all(&creds).unwrap();
    let by_key = SystemVault::open(&layout).unwrap();
    assert!(!by_key.unlock_from_credential_in(&creds).unwrap(), "no credential, no unlock");
    std::fs::write(creds.join(CREDENTIAL_NAME), format!("{}\n", key.as_str())).unwrap();
    assert!(by_key.unlock_from_credential_in(&creds).unwrap());
    assert!(by_key.vault.is_unlocked());

    // A stale credential is an error, not a silent "none".
    let stale = SystemVault::open(&layout).unwrap();
    std::fs::write(creds.join(CREDENTIAL_NAME), "00".repeat(32)).unwrap();
    assert!(stale.unlock_from_credential_in(&creds).is_err());
    assert!(!stale.vault.is_unlocked());
}
