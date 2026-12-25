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
    assert!(out.contains("is kept as"), "{out}");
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
    // Kiln's own file there is kept too once the .env names another, and so are two.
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
    shop.kiln_ok(&["git", "worktree", "remove", "shop", "t"]);
    assert_eq!(count(&shop.beside("shop-t-database.sqlite")), 1);
    assert_eq!(count(&shop.beside("shop-t-other.sqlite")), 0);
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

fn write(file: &std::path::Path, text: &str) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

const ADD: [&str; 6] = ["git", "worktree", "add", "shop", "x", "--new"];
const REMOVE: [&str; 5] = ["git", "worktree", "remove", "shop", "x"];

/// Whatever the `.env` says or doesn't, a database in the folder isn't deleted with it.
#[test]
fn every_sqlite_database_in_a_worktree_is_kept_however_it_is_named() {
    for env in [
        "DB_CONNECTION=sqlite\nDB_DATABASE=database/data.sqlite\n",
        "APP_NAME=Shop\n",
        "DB_URL=sqlite:///database/data.sqlite\n",
        "DB_CONNECTION=mysql\nDB_DATABASE=shop\n",
    ] {
        let shop = Project::new(env);
        shop.kiln_ok(&ADD);
        let tree = shop.beside("shop-x");
        std::fs::create_dir_all(tree.join("database")).unwrap();
        sql(
            &tree.join("database").join("data.sqlite"),
            "CREATE TABLE users (id INTEGER); INSERT INTO users VALUES (1);",
        );
        shop.kiln_ok(&REMOVE);
        assert!(!tree.exists());
        assert_eq!(count(&shop.beside("shop-x.sqlite")), 1, "{env}");
    }
}

/// Windows doesn't delete a file a program holds open. The worktree is whole, or gone.
#[test]
fn a_worktree_with_a_file_in_use_is_left_as_it_was() {
    let shop = Project::new("APP_URL=http://shop.test\nSECRET=mine\n");
    shop.kiln_ok(&ADD);
    let tree = shop.beside("shop-x");
    write(&tree.join(".env"), "SECRET=changed here\n");
    // As most programs open one: others may read it, not delete it.
    let held =
        std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::File::options().read(true), 1)
            .open(tree.join("index.php"))
            .unwrap();
    let (ok, out) = shop.kiln(&REMOVE);
    assert!(!ok && out.contains("in use"), "{out}");
    assert_eq!(
        std::fs::read_to_string(tree.join(".env")).unwrap(),
        "SECRET=changed here\n"
    );
    assert!(tree.join(".git").exists() && tree.join("index.php").exists());
    assert!(shop.kiln_ok(&["sites"]).contains("x.shop.test"));
    assert_eq!(shop.git(&["worktree", "list"]).lines().count(), 2);
    drop(held);
    shop.kiln_ok(&REMOVE);
    assert!(!tree.exists());
}

/// An add that fails after someone worked in the folder: their files stay, also those Git
/// ignores, and a `.env` that isn't as Kiln wrote it.
#[test]
fn a_failed_add_keeps_what_was_put_in_the_folder_meanwhile() {
    // The hook stands for whoever writes there while a long install runs; then it fails.
    for (what, theirs) in [
        ("printf 'ignored' > notes.sqlite", "notes.sqlite"),
        ("printf 'new' > notes.txt", "notes.txt"),
        ("rm .git", "index.php"),
    ] {
        let shop = Project::new("APP_URL=http://shop.test\n");
        let hook = shop
            .folder()
            .join(".git")
            .join("hooks")
            .join("post-checkout");
        write(&hook, &format!("#!/bin/sh\n{what}\nexit 1\n"));
        let (ok, out) = shop.kiln(&ADD);
        assert!(!ok, "{out}");
        assert!(shop.beside("shop-x").join(theirs).exists(), "{what}: {out}");
        assert!(out.contains("was kept"), "{what}: {out}");
    }
}

/// Two names of one project mean one folder: the second add waits its turn, and its failure
/// takes nothing of the first one's away.
#[test]
fn two_names_of_a_project_cant_make_or_remove_one_worktree_at_once() {
    let shop = Project::new("APP_URL=http://shop.test\n");
    let folder = shop.folder();
    shop.kiln_ok(&["link", "store", "--path", folder.to_str().unwrap()]);
    let hook = folder.join(".git").join("hooks").join("post-checkout");
    // The hook says when the first one is at work, and holds it there until it is told to go on.
    let (at_work, go_on) = (shop.beside("at-work"), shop.beside("go-on"));
    let slashes = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/");
    write(
        &hook,
        &format!(
            "#!/bin/sh\ntouch '{}'\nn=0\nwhile [ ! -f '{}' ] && [ $n -lt 300 ]; do sleep 0.2; n=$((n+1)); done\n",
            slashes(&at_work),
            slashes(&go_on)
        ),
    );
    let first = shop.command(&ADD).spawn().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !at_work.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "the first add never began"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let (ok, out) = shop.kiln(&["git", "worktree", "add", "store", "x", "--new"]);
    assert!(!ok && out.contains("another kiln"), "{out}");
    let (ok, out) = shop.kiln(&["git", "worktree", "remove", "store", "x"]);
    assert!(!ok && out.contains("another kiln"), "{out}");
    write(&go_on, "");
    let first = first.wait_with_output().unwrap();
    assert!(first.status.success());
    assert!(shop.beside("shop-x").join("index.php").exists());
    assert!(shop.kiln_ok(&["sites"]).contains("x.shop.test"));
}

/// What Kiln made for a worktree isn't another one's that is in the same folder later, and one
/// that can't be copied out, or that Git has locked, stops the removal with nothing touched.
#[test]
fn a_removal_that_is_refused_leaves_everything_as_it_was() {
    let shop = Project::new("DB_CONNECTION=sqlite\n");
    let add = [&ADD[..], &["--db", "empty"]].concat();
    shop.kiln_ok(&add);
    let tree = shop.beside("shop-x");
    let git = |args: &[&str]| shop.git(args);
    let path = tree.to_str().unwrap().to_owned();
    let delete = [&REMOVE[..], &["--delete-database"]].concat();

    git(&["worktree", "lock", &path]);
    let (ok, out) = shop.kiln(&REMOVE);
    assert!(!ok && out.contains("locked"), "{out}");
    assert!(tree.join("index.php").exists());
    assert!(shop.kiln_ok(&["sites"]).contains("x.shop.test"));
    git(&["worktree", "unlock", &path]);

    // A removal that was cut off had moved it out of its place: it goes on from there.
    kiln_sys::rename_replace(&tree, &shop.beside(".shop-x.kiln-removing")).unwrap();
    write(&shop.beside(".shop-x.kiln-removing").join("new.txt"), "x");
    let (ok, out) = shop.kiln(&REMOVE);
    assert!(!ok && out.contains("new.txt"), "{out}");
    std::fs::remove_file(tree.join("new.txt")).unwrap();

    write(
        &tree.join("database").join("odd.sqlite"),
        "encrypted, by its looks",
    );
    let (ok, out) = shop.kiln(&REMOVE);
    assert!(
        !ok && out.contains("odd.sqlite") && out.contains("Nothing was removed"),
        "{out}"
    );
    assert!(tree.join("database").join("odd.sqlite").exists());
    std::fs::remove_file(tree.join("database").join("odd.sqlite")).unwrap();

    // Taken away with Git and made again by hand: this database is the user's.
    git(&["worktree", "remove", "--force", &path]);
    git(&["worktree", "add", &path, "x"]);
    std::fs::create_dir_all(tree.join("database")).unwrap();
    sql(
        &tree.join("database").join("database.sqlite"),
        "CREATE TABLE users (id INTEGER);",
    );
    let (ok, out) = shop.kiln(&delete);
    assert!(!ok && out.contains("made no database"), "{out}");
    shop.kiln_ok(&REMOVE);
    assert_eq!(count(&shop.beside("shop-x.sqlite")), 0);
}

/// Composer can't start here, as this Kiln has no PHP: what Kiln wrote itself, the `.env`
/// among it, doesn't keep the worktree.
#[test]
fn a_failed_install_takes_its_own_files_away() {
    let shop = Project::new("APP_URL=http://shop.test\nDB_CONNECTION=sqlite\n");
    write(&shop.folder().join("composer.json"), "{}");
    shop.git(&["add", "-A"]);
    shop.git(&["commit", "-q", "-m", "composer"]);
    let (ok, out) = shop.kiln(&[&ADD[..], &["--db", "empty"]].concat());
    assert!(!ok && out.contains("nothing of it was kept"), "{out}");
    assert!(!shop.beside("shop-x").exists());
    assert_eq!(shop.git(&["worktree", "list"]).lines().count(), 1);
    let beside: Vec<_> = std::fs::read_dir(shop.folder().parent().unwrap())
        .unwrap()
        .collect();
    assert_eq!(beside.len(), 1, "{beside:?}");
}

/// Git can be told not to look at a file of its own: a change there is as good as uncommitted,
/// and Git would delete it without a word.
#[test]
fn changes_git_was_told_not_to_see_are_not_lost() {
    let shop = Project::new("A=b\n");
    let db = shop.folder().join("seed.sqlite");
    sql(&db, "CREATE TABLE users (id INTEGER);");
    write(&shop.folder().join("local.ini"), "debug=0\n");
    shop.git(&["add", "-f", "seed.sqlite", "local.ini"]);
    shop.git(&["commit", "-q", "-m", "seed"]);
    shop.kiln_ok(&ADD);
    let tree = shop.beside("shop-x");
    let path = tree.to_str().unwrap();
    let hide = |flag: &str, file: &str| shop.git(&["-C", path, "update-index", flag, file]);

    hide("--assume-unchanged", "local.ini");
    write(&tree.join("local.ini"), "debug=1\n");
    let (ok, out) = shop.kiln(&REMOVE);
    assert!(!ok && out.contains("local.ini"), "{out}");
    assert!(tree.join("local.ini").exists());
    write(&tree.join("local.ini"), "debug=0\n");

    hide("--skip-worktree", "seed.sqlite");
    sql(
        &tree.join("seed.sqlite"),
        "INSERT INTO users VALUES (1), (2);",
    );
    shop.kiln_ok(&REMOVE);
    assert_eq!(count(&shop.beside("shop-x.sqlite")), 2);

    // As Git has it, it is on the branch.
    shop.kiln_ok(&["git", "worktree", "add", "shop", "x"]);
    let kept = shop.beside("shop-x-2.sqlite");
    shop.kiln_ok(&REMOVE);
    assert!(!kept.exists());
}

/// Kiln stopped after Git had forgotten the worktree, before its folder was deleted: both
/// commands say where the work is, and removing it again finishes what is left to do.
#[test]
fn a_removal_cut_off_late_says_where_the_folder_is() {
    let shop = Project::new("A=b\n");
    shop.kiln_ok(&ADD);
    let (tree, aside) = (shop.beside("shop-x"), shop.beside(".shop-x.kiln-removing"));
    kiln_sys::rename_replace(&tree, &aside).unwrap();
    shop.git(&["worktree", "remove", tree.to_str().unwrap()]);
    let again = ["git", "worktree", "add", "shop", "x"];
    let (ok, out) = shop.kiln(&again);
    assert!(!ok && out.contains(".shop-x.kiln-removing"), "{out}");
    // Also when something, such as an editor, has made the worktree's folder again meanwhile.
    write(&tree.join("cache.txt"), "x");
    for command in [&again[..], &REMOVE] {
        let (ok, out) = shop.kiln(command);
        assert!(!ok && out.contains(".shop-x.kiln-removing"), "{out}");
    }
    assert!(tree.join("cache.txt").exists() && aside.join("index.php").exists());
    std::fs::remove_dir_all(&tree).unwrap();
    let out = shop.kiln_ok(&REMOVE);
    assert!(out.contains(".shop-x.kiln-removing"), "{out}");
    assert!(!shop.kiln_ok(&["sites"]).contains("x.shop.test"));
    assert!(
        aside.join("index.php").exists(),
        "it is the user's to look at"
    );
    std::fs::remove_dir_all(&aside).unwrap();
    shop.kiln_ok(&again);
}
