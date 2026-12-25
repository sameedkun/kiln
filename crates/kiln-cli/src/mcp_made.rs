//! What AI assistants made through `kiln mcp` ([ADR 0100]): the worktrees and databases they may
//! change or take away again without being allowed to change the user's own.
//!
//! [ADR 0100]: ../../../docs/adr/0100-what-assistants-may-do.md

use std::path::Path;

use kiln_state::StateStore;
use serde_json::{Value, json};

use crate::worktree_db::{Database, folder_key, mark, worktree_id};

/// The setting that holds it, as JSON.
const KEY: &str = "mcp.made";

/// A worktree an assistant made: its folder as [`folder_key`] writes it, and its id. The folder
/// may hold another one by now.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Worktree {
    folder: String,
    id: String,
}

/// A database an assistant made, with its mark: its name may be another one's by now.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Marked {
    database: Database,
    mark: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Made {
    worktrees: Vec<Worktree>,
    databases: Vec<Marked>,
}

impl Made {
    fn read(store: &StateStore) -> Self {
        let value: Value = store
            .setting(KEY)
            .ok()
            .flatten()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let list = |key: &str| value[key].as_array().cloned().unwrap_or_default();
        let text = |v: &Value, key: &str| v[key].as_str().map(str::to_owned);
        Self {
            worktrees: list("worktrees")
                .iter()
                .filter_map(|v| {
                    Some(Worktree {
                        folder: text(v, "folder")?,
                        id: text(v, "id")?,
                    })
                })
                .collect(),
            databases: list("databases")
                .iter()
                .filter_map(|v| {
                    Some(Marked {
                        database: Database::from_json(v)?,
                        mark: text(v, "mark")?,
                    })
                })
                .collect(),
        }
    }

    fn save(&self, store: &mut StateStore) -> Result<(), String> {
        let marked = |d: &Marked| {
            let mut v = d.database.to_json();
            v["mark"] = d.mark.as_str().into();
            v
        };
        let value = json!({
            "worktrees": self.worktrees.iter().map(|w| json!({"folder": w.folder, "id": w.id})).collect::<Vec<_>>(),
            "databases": self.databases.iter().map(marked).collect::<Vec<_>>(),
        });
        store
            .set_setting(KEY, &value.to_string())
            .map_err(|e| e.to_string())
    }

    /// Whether the worktree in `tree` is one of these, itself and not only its folder.
    fn has_worktree(&self, tree: &Path) -> bool {
        let folder = folder_key(tree);
        worktree_id(tree).is_some_and(|id| self.worktrees.contains(&Worktree { folder, id }))
    }

    /// Whether the database called `name` on `on`, which has `mark` now, is one of these.
    fn has_database(&self, on: &str, name: &str, mark: Option<&str>) -> bool {
        self.databases.iter().any(|d| {
            d.database.on == on
                && d.database.name.eq_ignore_ascii_case(name)
                && Some(d.mark.as_str()) == mark
        })
    }
}

/// Changes the list, if `change` does. The caller holds the change lock.
fn update(store: &mut StateStore, change: impl FnOnce(&mut Made)) -> Result<(), String> {
    let before = Made::read(store);
    let mut after = before.clone();
    change(&mut after);
    if after == before {
        return Ok(());
    }
    after.save(store)
}

/// Set for the commands `kiln mcp` runs: what they make is an assistant's.
pub const FOR_ASSISTANT: &str = "KILN_FOR_ASSISTANT";

/// Whether this command runs for an assistant.
#[must_use]
pub fn for_assistant() -> bool {
    std::env::var_os(FOR_ASSISTANT).is_some()
}

/// Remembers what this command has just made, if it runs for an assistant. By the command itself:
/// an assistant's connection may be gone before a worktree is done. A database nothing can tell
/// from a later one of its name isn't remembered: it counts as the user's. The caller holds the
/// change lock.
pub fn note(
    store: &mut StateStore,
    worktree: Option<&Path>,
    database: Option<&Database>,
) -> Result<(), String> {
    if !for_assistant() {
        return Ok(());
    }
    let worktree = worktree.and_then(|tree| {
        Some(Worktree {
            folder: folder_key(tree),
            id: worktree_id(tree)?,
        })
    });
    let database = database.and_then(|d| {
        Some(Marked {
            mark: mark(d)?,
            database: d.clone(),
        })
    });
    remember(store, worktree, database)
}

fn remember(
    store: &mut StateStore,
    worktree: Option<Worktree>,
    database: Option<Marked>,
) -> Result<(), String> {
    update(store, |made| {
        if let Some(tree) = worktree {
            made.worktrees.retain(|w| w.folder != tree.folder);
            made.worktrees.push(tree);
        }
        if let Some(d) = database {
            made.databases.retain(|o| o.database != d.database);
            made.databases.push(d);
        }
    })
}

/// The worktree in the folder `key` is gone, or made anew by someone else.
pub fn forget_worktree(store: &mut StateStore, key: &str) -> Result<(), String> {
    update(store, |made| made.worktrees.retain(|w| w.folder != key))
}

/// A database (or, without a name, every one) is gone from the service `on`.
pub fn forget_databases(
    store: &mut StateStore,
    on: &str,
    name: Option<&str>,
) -> Result<(), String> {
    update(store, |made| {
        made.databases.retain(|d| {
            d.database.on != on || name.is_some_and(|n| !d.database.name.eq_ignore_ascii_case(n))
        });
    })
}

/// Kiln made a database marked `old` again itself, in a rollback: it is `new` now.
pub fn replaced(
    store: &mut StateStore,
    on: &str,
    old: &str,
    new: Option<&str>,
) -> Result<(), String> {
    update(store, |made| {
        made.databases.retain_mut(|d| {
            if d.database.on == on && d.mark == old {
                match new {
                    Some(new) => new.clone_into(&mut d.mark),
                    None => return false,
                }
            }
            true
        });
    })
}

/// Whether an assistant made the database, and no site uses it but in a worktree one made: one
/// that the user has since pointed a site of theirs at is theirs.
pub fn is_assistants(on: &str, name: &str) -> bool {
    let Ok(store) = crate::web::open_store() else {
        return false;
    };
    let made = Made::read(&store);
    let database = Database {
        on: on.to_owned(),
        name: name.to_owned(),
    };
    if !made.has_database(on, name, mark(&database).as_deref()) {
        return false;
    }
    crate::worktree_db::projects_using(&database)
        .is_ok_and(|all| all.iter().all(|(_, p)| made.has_worktree(p)))
}

/// Whether an assistant made `site`'s worktree on `branch`.
pub fn is_assistants_worktree(site: &str, branch: &str) -> bool {
    let Ok(store) = crate::web::open_store() else {
        return false;
    };
    let made = Made::read(&store);
    crate::git::site(site)
        .and_then(|(_, project)| crate::git::worktrees(&project))
        .is_ok_and(|trees| {
            trees
                .iter()
                .find(|(_, b)| b.as_deref() == Some(branch))
                .is_some_and(|(path, _)| made.has_worktree(path))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_assistants_made_is_known_by_more_than_its_name() {
        let mut store = StateStore::open_in_memory().unwrap();
        assert_eq!(Made::read(&store), Made::default());
        let shop = |mark: &str| Marked {
            database: Database {
                on: "mysql-9.7".into(),
                name: "Shop_x".into(),
            },
            mark: mark.into(),
        };
        let tree = |id: &str| Worktree {
            folder: "D:/shop-x".into(),
            id: id.into(),
        };
        // Made again by an assistant: the later one counts.
        for n in ["1", "2"] {
            remember(&mut store, Some(tree(n)), Some(shop(n))).unwrap();
        }
        let made = Made::read(&store);
        assert_eq!((made.worktrees.len(), made.databases.len()), (1, 1));
        let has = |made: &Made, mark| made.has_database("mysql-9.7", "shop_X", mark);
        assert!(has(&made, Some("2")));
        assert!(!has(&made, Some("1")) && !has(&made, None));
        assert!(!made.has_database("mysql-8.4", "shop_x", Some("2")));
        // Rolled back by Kiln, it is still the same one.
        replaced(&mut store, "mysql-9.7", "2", Some("3")).unwrap();
        assert!(has(&Made::read(&store), Some("3")));
        forget_databases(&mut store, "mysql-9.7", Some("other")).unwrap();
        assert!(has(&Made::read(&store), Some("3")));
        forget_databases(&mut store, "mysql-9.7", Some("SHOP_X")).unwrap();
        forget_worktree(&mut store, "D:/shop-x").unwrap();
        assert_eq!(Made::read(&store), Made::default());
    }

    #[test]
    fn a_folder_isnt_an_assistants_by_its_path_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (tree, git) = (dir.path().join("shop-x"), dir.path().join("git"));
        std::fs::create_dir(&tree).unwrap();
        std::fs::create_dir(&git).unwrap();
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", git.display())).unwrap();
        let id = crate::worktree_db::give_id(&tree).unwrap();
        let mut made = Made::default();
        made.worktrees.push(Worktree {
            folder: folder_key(&tree),
            id,
        });
        assert!(made.has_worktree(&tree));
        // Another worktree there since, made by Git, then by Kiln for the user.
        std::fs::remove_dir_all(&git).unwrap();
        std::fs::create_dir(&git).unwrap();
        assert!(!made.has_worktree(&tree));
        crate::worktree_db::give_id(&tree).unwrap();
        assert!(!made.has_worktree(&tree));
    }
}
