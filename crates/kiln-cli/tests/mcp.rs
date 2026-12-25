//! `kiln mcp` as an assistant uses it: the real binary and real Git, in a sandbox with
//! its own APPDATA and LOCALAPPDATA (ADR 0100). With `MySQL` and Laravel it is in
//! `tests/ci/windows-services.ps1`.

#![cfg(windows)]

mod project;

use std::io::Write;

use project::{Project, session};
use serde_json::{Value, json};

fn log(project: &Project) -> String {
    let sources = project.kiln_ok(&["--json", "logs"]);
    let sources: Value = serde_json::from_str(sources.lines().last().unwrap()).unwrap();
    let log = sources["data"]["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "assistants")
        .expect("Kiln lists it with its logs");
    std::fs::read_to_string(log["path"].as_str().unwrap()).unwrap()
}

const LEVEL: &str = "needs `change`";

fn add(branch: &str, database: &str) -> (&'static str, Value) {
    (
        "kiln_worktree_add",
        json!({"site": "shop", "branch": branch, "database": database}),
    )
}

fn remove(branch: &str) -> (&'static str, Value) {
    (
        "kiln_worktree_remove",
        json!({"site": "shop", "branch": branch}),
    )
}

#[test]
fn an_assistant_works_on_worktrees_of_its_own_and_nothing_else() {
    let shop = Project::of_plain_files();
    shop.kiln_ok(&["git", "worktree", "add", "shop", "users", "--new"]);

    // Only reading, by default.
    let list = ("kiln_worktrees", json!({"site": "shop"}));
    let said = session(&shop, &[list, add("a", "empty")]);
    assert!(
        !said[0].1 && said[0].0.contains("users.shop.test"),
        "{said:?}"
    );
    assert!(
        said[1].1 && said[1].0.contains("kiln mcp access isolate"),
        "{said:?}"
    );
    assert!(!shop.beside("shop-a").exists());

    // Its own worktree, and only that.
    shop.kiln_ok(&["mcp", "access", "isolate"]);
    let said = session(
        &shop,
        &[
            add("a", "empty"),
            add("b", "shared"),
            remove("users"),
            remove("a"),
        ],
    );
    assert!(!said[0].1 && said[0].0.contains("a.shop.test"), "{said:?}");
    assert!(said[1].1 && said[1].0.contains(LEVEL), "{said:?}");
    assert!(said[2].1 && said[2].0.contains(LEVEL), "{said:?}");
    assert!(!said[3].1, "{said:?}");
    assert!(shop.beside("shop-users").exists());
    assert!(!shop.beside("shop-a").exists() && !shop.beside("shop-b").exists());

    // The user's, in the folder an assistant's was in: made with Kiln, then with Git while Kiln
    // still has the assistant's on its list.
    shop.kiln_ok(&["git", "worktree", "add", "shop", "a"]);
    let said = session(&shop, &[remove("a")]);
    assert!(said[0].1 && said[0].0.contains(LEVEL), "{said:?}");
    let said = session(&shop, &[add("c", "empty")]);
    assert!(!said[0].1, "{said:?}");
    let tree = shop.beside("shop-c");
    let path = tree.to_str().unwrap();
    shop.git(&["worktree", "remove", "--force", path]);
    shop.git(&["worktree", "add", path, "c"]);
    let said = session(&shop, &[remove("c")]);
    assert!(said[0].1 && said[0].0.contains(LEVEL), "{said:?}");
    assert!(tree.join("index.html").exists());
    shop.kiln_ok(&["mcp", "access", "change"]);
    let said = session(&shop, &[remove("a"), remove("c")]);
    assert!(!said[0].1 && !said[1].1, "{said:?}");

    // What was changed, and what was refused, by whom.
    let log = log(&shop);
    let ends = |state: &str| log.lines().filter(|l| l.ends_with(state)).count();
    assert_eq!((ends(" started"), ends(" done")), (5, 5), "{log}");
    assert_eq!(ends(" refused: needs change"), 4, "{log}");
    assert_eq!(ends(" refused: needs isolate"), 1, "{log}");
    assert!(log.lines().all(|l| l.contains("Z ci/1 ")), "{log}");
}

/// Where Kiln can't ask the app which databases it uses, an assistant doesn't get to find out:
/// code with a database of its own in it, or an app that isn't Laravel's.
#[test]
fn an_assistant_gets_no_worktree_that_may_share_a_database_unseen() {
    let shop = Project::new("DB_CONNECTION=sqlite\n");
    std::fs::create_dir_all(shop.folder().join("database")).unwrap();
    std::fs::write(shop.folder().join("database").join("database.sqlite"), "").unwrap();
    shop.kiln_ok(&["mcp", "access", "isolate"]);
    let said = session(&shop, &[add("a", "empty"), add("b", "copy")]);
    for (text, error) in &said {
        assert!(*error && text.contains(LEVEL), "{text}");
    }
    let bare = Project::new("APP_NAME=x\n");
    bare.kiln_ok(&["mcp", "access", "isolate"]);
    let said = session(&bare, &[add("a", "empty")]);
    assert!(
        said[0].1 && said[0].0.contains("no DB_CONNECTION"),
        "{said:?}"
    );
    for project in [&shop, &bare] {
        assert_eq!(project.git(&["worktree", "list"]).lines().count(), 1);
        assert_eq!(project.git(&["branch"]).trim(), "* main");
    }
    // The user may, and is told.
    let args = [
        "git", "worktree", "add", "shop", "a", "--new", "--db", "empty",
    ];
    shop.kiln_ok(&args);
}

/// Whether a kiln is making or removing a worktree.
fn busy(project: &Project) -> bool {
    std::fs::read_dir(project.local().join("worktrees")).is_ok_and(|mut d| d.next().is_some())
}

/// An assistant whose connection ends while its worktree is being made, as when its program is
/// closed or gives up waiting: the worktree is finished, and still its own to remove.
#[test]
fn what_is_made_after_the_connection_is_gone_is_still_the_assistants() {
    let shop = Project::of_plain_files();
    shop.kiln_ok(&["mcp", "access", "isolate"]);
    let mut child = shop
        .command(&["mcp"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
        "name": "kiln_worktree_add",
        "arguments": {"site": "shop", "branch": "x"},
        "_meta": {"progressToken": "t"},
    }});
    writeln!(child.stdin.as_mut().unwrap(), "{call}").unwrap();
    // The first thing it hears is how far it is.
    let mut first = String::new();
    std::io::BufRead::read_line(
        &mut std::io::BufReader::new(child.stdout.take().unwrap()),
        &mut first,
    )
    .unwrap();
    assert!(first.contains("notifications/progress"), "{first}");
    child.kill().unwrap();
    child.wait().unwrap();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !shop.kiln_ok(&["sites"]).contains("x.shop.test") || busy(&shop) {
        assert!(
            std::time::Instant::now() < deadline,
            "it was never finished"
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let said = session(
        &shop,
        &[(
            "kiln_worktree_remove",
            json!({"site": "shop", "branch": "x"}),
        )],
    );
    assert!(!said[0].1, "{said:?}");
    // The record has the change that was never answered.
    let log = log(&shop);
    assert!(log.lines().next().unwrap().ends_with(" started"), "{log}");
}

#[test]
fn turning_changes_off_takes_everything_back() {
    let shop = Project::new("A=b\n");
    let level = || shop.kiln_ok(&["--json", "mcp", "access"]);
    shop.kiln_ok(&["mcp", "access", "isolate"]);
    shop.kiln_ok(&["mcp", "allow-changes", "on"]);
    let now = level();
    assert!(
        now.contains(r#""access":"isolate""#) && now.contains(r#""allow_changes":true"#),
        "{now}"
    );
    shop.kiln_ok(&["mcp", "allow-changes", "off"]);
    assert!(level().contains(r#""access":"read""#));
    // A level says all of it.
    shop.kiln_ok(&["mcp", "allow-changes", "on"]);
    shop.kiln_ok(&["mcp", "access", "isolate"]);
    assert!(level().contains(r#""allow_changes":false"#));
}
