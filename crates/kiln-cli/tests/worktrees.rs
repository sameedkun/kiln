//! `kiln git worktree` with the real binary and the real Git, in a sandbox with its own APPDATA
//! and LOCALAPPDATA (ADR 0098). Nothing here needs a server: those with databases of their own
//! on `MySQL` are in `databases.rs`, and with Laravel, Composer and a web server in
//! `tests/ci/windows-services.ps1`.

#![cfg(windows)]

mod project;

use project::Project;

const SQLITE: &str = "APP_NAME=Shop\nAPP_URL=http://shop.test\nDB_CONNECTION=sqlite\n";

fn sql(file: &std::path::Path, sql: &str) {
    rusqlite::Connection::open(file)
        .unwrap()
        .execute_batch(sql)
        .unwrap();
}

fn count(file: &std::path::Path) -> i64 {
    rusqlite::Connection::open(file)
        .unwrap()
        .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn a_worktree_gets_its_own_address_and_shares_the_database_unless_told_otherwise() {
    let shop = Project::new("APP_URL=http://shop.test\nDB_CONNECTION=tenant\nS=shop.test\n");
    let out = shop.kiln_ok(&["git", "worktree", "add", "shop", "feature/x", "--new"]);
    assert!(out.contains("Ready: http://feature-x.shop.test"), "{out}");
    assert!(out.contains("still names shop.test in S"), "{out}");
    let tree = shop.beside("shop-feature-x");
    assert_eq!(
        std::fs::read_to_string(tree.join(".env")).unwrap(),
        "APP_URL=http://feature-x.shop.test\nDB_CONNECTION=tenant\nS=shop.test\n"
    );
    assert_eq!(
        shop.env(),
        "APP_URL=http://shop.test\nDB_CONNECTION=tenant\nS=shop.test\n"
    );

    // One of its own can't be had here, and nothing is made to find that out.
    let (ok, out) = shop.kiln(&[
        "git", "worktree", "add", "shop", "y", "--new", "--db", "empty",
    ]);
    assert!(!ok && out.contains("tenant"), "{out}");
    assert!(!shop.beside("shop-y").exists());
    assert!(!shop.git(&["branch"]).contains('y'));

    // Uncommitted work is never taken away; then the folder goes, and the branch stays.
    std::fs::write(tree.join("new.txt"), "x").unwrap();
    let remove = ["git", "worktree", "remove", "shop", "feature/x"];
    let (ok, out) = shop.kiln(&remove);
    assert!(!ok && out.contains("new.txt"), "{out}");
    assert!(shop.kiln_ok(&["sites"]).contains("feature-x.shop.test"));
    std::fs::remove_file(tree.join("new.txt")).unwrap();
    // Laravel's storage link, a junction: Git leaves it, and its folder, behind (I-124).
    std::fs::create_dir_all(tree.join("public")).unwrap();
    let link = tree.join("public").join("storage");
    let precious = shop.beside("precious");
    std::fs::create_dir(&precious).unwrap();
    std::fs::write(precious.join("a.txt"), "x").unwrap();
    project::junction(&link, &precious);
    let (ok, out) = shop.kiln(&[&remove[..], &["--delete-database"]].concat());
    assert!(!ok && out.contains("made no database"), "{out}");
    shop.kiln_ok(&remove);
    assert!(!tree.exists());
    assert!(precious.join("a.txt").exists());
    assert!(!shop.kiln_ok(&["sites"]).contains("feature-x"));
    assert!(shop.git(&["branch"]).contains("feature/x"));
    // And again, on the branch that is there now.
    shop.kiln_ok(&["git", "worktree", "add", "shop", "feature/x"]);
}

#[test]
fn an_sqlite_database_is_shared_empty_or_copied_and_never_lost_with_its_worktree() {
    let shop = Project::new(SQLITE);
    let main = shop.folder().join("database").join("database.sqlite");
    std::fs::create_dir_all(main.parent().unwrap()).unwrap();
    sql(
        &main,
        "CREATE TABLE users (id INTEGER); INSERT INTO users VALUES (1);",
    );
    let add = |branch: &str, db: &str| {
        shop.kiln_ok(&[
            "git", "worktree", "add", "shop", branch, "--new", "--db", db,
        ])
    };
    let env = |branch: &str| {
        std::fs::read_to_string(shop.beside(&format!("shop-{branch}")).join(".env")).unwrap()
    };
    let own = |branch: &str| {
        shop.beside(&format!("shop-{branch}"))
            .join("database")
            .join("database.sqlite")
    };

    // Shared: each folder would have a file of its own by default, so the project's is named.
    let out = add("s", "shared");
    assert!(out.contains("shares shop.test's database"), "{out}");
    let named = project::in_env(&main);
    assert!(env("s").contains(&named), "{named}: {}", env("s"));
    add("e", "empty");
    assert_eq!(std::fs::metadata(own("e")).unwrap().len(), 0);
    assert!(!env("e").contains("DB_DATABASE"), "{}", env("e"));
    add("c", "copy");
    assert_eq!(count(&own("c")), 1);
    sql(&own("c"), "INSERT INTO users VALUES (2), (3);");
    sql(&own("e"), "CREATE TABLE users (id INTEGER);");
    assert_eq!(
        (count(&main), count(&own("c")), count(&own("e"))),
        (1, 3, 0)
    );

    // Gone with its folder, unless Kiln puts it somewhere first.
    let out = shop.kiln_ok(&["git", "worktree", "remove", "shop", "c"]);
    let kept = shop.beside("shop-c.sqlite");
    assert!(out.contains("Its database is kept as"), "{out}");
    assert_eq!(count(&kept), 3);
    let out = shop.kiln_ok(&[
        "git",
        "worktree",
        "remove",
        "shop",
        "e",
        "--delete-database",
    ]);
    assert!(out.contains("a snapshot is kept"), "{out}");
    assert!(!shop.beside("shop-e.sqlite").exists());
    let snapshots = shop.local().join("worktrees").join("snapshots");
    assert_eq!(std::fs::read_dir(&snapshots).unwrap().count(), 1);
    // Kiln's own file there is kept too once the .env names another; two aren't chosen between.
    add("m", "copy");
    let tree = shop.beside("shop-m");
    std::fs::write(tree.join(".env"), "DB_CONNECTION=mysql\n").unwrap();
    shop.kiln_ok(&["git", "worktree", "remove", "shop", "m"]);
    assert_eq!(count(&shop.beside("shop-m.sqlite")), 1);
    add("t", "copy");
    let tree = shop.beside("shop-t");
    let other = tree.join("other.sqlite");
    sql(&other, "CREATE TABLE users (id INTEGER);");
    let env = format!("DB_CONNECTION=sqlite\nDB_DATABASE={}\n", other.display());
    std::fs::write(tree.join(".env"), env).unwrap();
    let (ok, out) = shop.kiln(&["git", "worktree", "remove", "shop", "t"]);
    assert!(!ok && out.contains("two SQLite databases"), "{out}");
    assert!(other.exists() && own("t").exists());
    // The project's own is not the worktree's to delete.
    let (ok, out) = shop.kiln(&[
        "git",
        "worktree",
        "remove",
        "shop",
        "s",
        "--delete-database",
    ]);
    assert!(!ok && out.contains("made no database"), "{out}");
    shop.kiln_ok(&["git", "worktree", "remove", "shop", "s"]);
    assert_eq!(count(&main), 1);
}

#[test]
fn a_failed_add_leaves_nothing_of_its_own_and_everything_of_others() {
    let shop = Project::new(SQLITE);
    // Nothing to copy.
    let add = [
        "git", "worktree", "add", "shop", "x", "--new", "--db", "copy",
    ];
    let (ok, out) = shop.kiln(&add);
    assert!(!ok && out.contains("nothing of it was kept"), "{out}");
    let clean = || {
        assert!(!shop.beside("shop-x").exists());
        assert!(!shop.git(&["branch"]).contains('x'));
        assert!(!shop.kiln_ok(&["sites"]).contains("x.shop"));
        assert_eq!(shop.git(&["worktree", "list"]).lines().count(), 1);
    };
    clean();
    // A hook that fails leaves a whole worktree behind it.
    let hook = shop
        .folder()
        .join(".git")
        .join("hooks")
        .join("post-checkout");
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    let (ok, out) = shop.kiln(&["git", "worktree", "add", "shop", "x", "--new"]);
    assert!(!ok, "{out}");
    clean();
    std::fs::remove_file(&hook).unwrap();
    // A branch that was there stays, as do a folder and a site that are in the way.
    shop.git(&["branch", "there"]);
    std::fs::create_dir(shop.beside("shop-there")).unwrap();
    let (ok, out) = shop.kiln(&["git", "worktree", "add", "shop", "there"]);
    assert!(!ok && out.contains("already exists"), "{out}");
    std::fs::remove_dir(shop.beside("shop-there")).unwrap();
    let other = shop.beside("other");
    std::fs::create_dir(&other).unwrap();
    let path = other.to_str().unwrap();
    shop.kiln_ok(&["link", "there.shop", "--path", path]);
    let (ok, out) = shop.kiln(&["git", "worktree", "add", "shop", "there"]);
    assert!(!ok && out.contains("already a site"), "{out}");
    assert!(shop.git(&["branch"]).contains("there"));
    assert!(other.exists());
    for (branch, new, why) in [
        ("nope", false, "--new makes it"),
        ("there", true, "leave out --new"),
    ] {
        let mut args = vec!["git", "worktree", "add", "shop", branch];
        args.extend(new.then_some("--new"));
        let (ok, out) = shop.kiln(&args);
        assert!(!ok && out.contains(why), "{out}");
    }
}

/// A project that commits its `.env` can't name another database there without a change to
/// commit; one that doesn't ignore it has a worktree that Git won't remove, which is said.
#[test]
fn an_env_that_git_sees_is_not_changed_behind_the_users_back() {
    let shop = Project::committing_env(SQLITE);
    let (ok, out) = shop.kiln(&[
        "git", "worktree", "add", "shop", "x", "--new", "--db", "empty",
    ]);
    assert!(!ok && out.contains("has its .env in Git"), "{out}");
    assert!(!shop.beside("shop-x").exists());
    shop.kiln_ok(&["git", "worktree", "add", "shop", "x", "--new"]);
    let tree = shop.beside("shop-x");
    assert_eq!(
        std::fs::read_to_string(tree.join(".env"))
            .unwrap()
            .replace('\r', ""),
        SQLITE
    );
    shop.kiln_ok(&["git", "worktree", "remove", "shop", "x"]);

    let shop = Project::seeing_env(SQLITE);
    shop.kiln_ok(&["git", "worktree", "add", "shop", "x", "--new"]);
    let (ok, out) = shop.kiln(&["git", "worktree", "remove", "shop", "x"]);
    assert!(!ok && out.contains("uncommitted changes (.env)"), "{out}");
    // A failed one is Kiln's own to take away all the same.
    let (ok, out) = shop.kiln(&[
        "git", "worktree", "add", "shop", "y", "--new", "--db", "copy",
    ]);
    assert!(!ok && out.contains("nothing of it was kept"), "{out}");
    assert!(!shop.beside("shop-y").exists());
}
