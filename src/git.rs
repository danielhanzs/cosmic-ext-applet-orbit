// SPDX-License-Identifier: GPL-3.0-only

//! Local Git repository scanner: finds repositories under configured roots and
//! reads branch, ahead/behind, and dirty/untracked counts via `git status --porcelain=v2 --branch`.

use futures::StreamExt;

/// Summary of one local Git repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    pub name: String,
    pub path: String,
    pub branch: String,
    pub dirty: usize,
    pub untracked: usize,
    pub ahead: usize,
    pub behind: usize,
}

impl Repo {
    pub fn is_clean(&self) -> bool {
        self.dirty == 0 && self.untracked == 0
    }
}

/// Expands a leading `~` to `$HOME`.
pub fn expand_home(path: &str) -> String {
    let path = path.trim();
    match (path.strip_prefix('~'), std::env::var("HOME")) {
        (Some(rest), Ok(home)) if rest.is_empty() || rest.starts_with('/') => format!("{home}{rest}"),
        _ => path.to_string(),
    }
}

/// The repositories among what `find` found (the paths of `.git`s under
/// `roots`), at most `max`: none in a hidden folder or one of builds' and
/// dependencies', nor inside another repository (a submodule is its own).
fn repos_in(found: &str, roots: &[String], max: usize) -> Vec<String> {
    const SKIP: [&str; 5] = ["node_modules", "target", "dist", "build", "vendor"];
    let mut repos: Vec<&str> = found
        .lines()
        .filter_map(|line| line.strip_suffix("/.git"))
        .filter(|repo| {
            // Judged below its root: the root is the user's choice, hidden or not.
            let below = roots.iter().find_map(|root| repo.strip_prefix(root.as_str())).unwrap_or(repo);
            !below.split('/').any(|part| part.starts_with('.') || SKIP.contains(&part))
        })
        .collect();
    repos.sort_unstable();
    let mut kept: Vec<String> = Vec::new();
    for repo in repos {
        if !kept.iter().any(|outer| repo.strip_prefix(outer.as_str()).is_some_and(|rest| rest.starts_with('/'))) {
            kept.push(repo.to_string());
        }
    }
    kept.truncate(max);
    kept
}

/// Parses `git status --porcelain=v2 --branch` output.
pub fn parse_porcelain_v2(name: String, path: String, out: &str) -> Repo {
    let mut branch = String::from("HEAD");
    let mut dirty = 0usize;
    let mut untracked = 0usize;
    let mut ahead = 0usize;
    let mut behind = 0usize;

    for line in out.lines() {
        if let Some(rest) = line.strip_prefix("# branch.head ") {
            let b = rest.trim();
            if !b.is_empty() && b != "(detached)" {
                branch = b.to_string();
            } else if b == "(detached)" {
                branch = "detached".to_string();
            }
        } else if let Some(rest) = line.strip_prefix("# branch.ab ") {
            for part in rest.split_whitespace() {
                if let Some(n) = part.strip_prefix('+') {
                    ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = part.strip_prefix('-') {
                    behind = n.parse().unwrap_or(0);
                }
            }
        } else if line.starts_with("1 ") || line.starts_with("2 ") || line.starts_with("u ") {
            dirty += 1;
        } else if line.starts_with("? ") {
            untracked += 1;
        }
    }

    Repo { name, path, branch, dirty, untracked, ahead, behind }
}

/// Returns true when a repository's `.git/config` defines custom `[filter ...]`
/// or `[include*]` sections that could invoke arbitrary external commands
/// during `git status`.
pub(crate) fn has_unsafe_config(config_text: &str) -> bool {
    config_text.lines().any(|line| {
        let trimmed = line.trim_start();
        if !trimmed.starts_with('[') {
            return false;
        }
        let lower = trimmed.to_ascii_lowercase();
        lower.starts_with("[filter") || lower.starts_with("[include")
    })
}

/// One repository's state. Read only: no index refreshed (its lock would
/// stop the user's own git meanwhile), no file monitor or hooks started, and
/// repositories with `[filter]` / `[include]` entries in `.git/config` are
/// skipped so untrusted clones cannot execute external filter drivers.
async fn status(path: String) -> Option<Repo> {
    if !path.starts_with('/') {
        return None;
    }
    if !crate::host::in_flatpak() {
        let cfg_path = std::path::Path::new(&path).join(".git/config");
        if let Ok(cfg) = crate::config::read_regular_string(&cfg_path, 256 * 1024)
            && has_unsafe_config(&cfg)
        {
            tracing::warn!("git: skipping repository with filter/include config: {path}");
            return None;
        }
    }
    let name = path.rsplit('/').next().unwrap_or_default().to_string();
    let script = r#"cfg="$1/.git/config"
if [ -f "$cfg" ] && grep -qiE '^[[:space:]]*\[(filter|include)' "$cfg" 2>/dev/null; then
    exit 2
fi
exec git --no-optional-locks -c core.fsmonitor=false -c core.hooksPath=/dev/null -C "$1" status --porcelain=v2 --branch"#;
    let out = crate::host::output("sh", &["-c", script, "--", &path], 4).await.ok()?;
    Some(parse_porcelain_v2(name, path, &out))
}

/// Scans the configured roots (two folders deep) and returns repository
/// statuses sorted with dirty repos first, then alphabetically. Looked for
/// on the host: a sandbox doesn't see the user's folders.
pub async fn scan(roots: Vec<String>) -> Vec<Repo> {
    // Absolute ones only: `find` would read anything else as its options.
    let roots: Vec<String> = roots.iter().map(|r| expand_home(r).trim_end_matches('/').to_string()).filter(|r| r.starts_with('/')).collect();
    if roots.is_empty() {
        return Vec::new();
    }
    // Quiet about a root that isn't there, with what the others hold.
    let mut args = vec!["-c", r#"find "$@" -maxdepth 3 -name .git 2>/dev/null; true"#, "sh"];
    args.extend(roots.iter().map(String::as_str));
    let found = crate::host::output("sh", &args, 6).await.unwrap_or_default();
    // A few at a time: each is a process reading a whole working tree.
    let mut repos: Vec<Repo> = futures::stream::iter(repos_in(&found, &roots, 32)).map(status).buffer_unordered(4).filter_map(|repo| async { repo }).collect().await;
    repos.sort_by(|a, b| {
        let a_dirty = !a.is_clean() || a.ahead > 0 || a.behind > 0;
        let b_dirty = !b.is_clean() || b.ahead > 0 || b.behind > 0;
        b_dirty.cmp(&a_dirty).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    repos
}

/// Made-up repositories for a preview's screenshots.
pub fn preview() -> Vec<Repo> {
    let repo = |name: &str, branch: &str, dirty, untracked, ahead| Repo {
        name: name.into(),
        path: format!("/home/user/Projects/{name}"),
        branch: branch.into(),
        dirty,
        untracked,
        ahead,
        behind: 0,
    };
    vec![repo("website", "feature/landing", 3, 1, 2), repo("dotfiles", "main", 0, 0, 0), repo("notes", "main", 0, 0, 0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain_v2() {
        let sample = "\
# branch.oid 1234567
# branch.head main
# branch.upstream origin/main
# branch.ab +2 -1
1 .M N... 100644 100644 100644 aaa bbb src/main.rs
2 R. N... 100644 100644 100644 aaa bbb R100 src/b.rs\tsrc/a.rs
? notes.txt
";
        let repo = parse_porcelain_v2("orbit".into(), "/tmp/orbit".into(), sample);
        assert_eq!(repo.branch, "main");
        assert_eq!(repo.ahead, 2);
        assert_eq!(repo.behind, 1);
        assert_eq!(repo.dirty, 2);
        assert_eq!(repo.untracked, 1);
        assert!(!repo.is_clean());
    }

    #[test]
    fn parses_detached_clean() {
        let sample = "# branch.oid 1234567\n# branch.head (detached)\n";
        let repo = parse_porcelain_v2("lib".into(), "/tmp/lib".into(), sample);
        assert_eq!(repo.branch, "detached");
        assert!(repo.is_clean());
    }

    #[test]
    fn finds_repositories_among_what_find_printed() {
        let roots = ["/home/u/Projects".to_string(), "/home/u/.dotfiles".to_string()];
        let found = "\
/home/u/Projects/orbit/.git
/home/u/Projects/orbit/vendor/lib/.git
/home/u/Projects/web/node_modules/pkg/.git
/home/u/Projects/.cache/tool/.git
/home/u/Projects/work/api/.git
/home/u/Projects/work/api-docs/.git
/home/u/.dotfiles/.git
/home/u/Projects/notes/.gitignore
";
        assert_eq!(
            repos_in(found, &roots, 32),
            ["/home/u/.dotfiles", "/home/u/Projects/orbit", "/home/u/Projects/work/api", "/home/u/Projects/work/api-docs"]
        );
        assert_eq!(repos_in(found, &roots, 2).len(), 2);
        assert!(repos_in("", &roots, 32).is_empty());
    }

    #[test]
    fn a_tilde_is_home() {
        let home = std::env::var("HOME").unwrap_or_default();
        assert_eq!(expand_home(" ~/Projects "), format!("{home}/Projects"));
        assert_eq!(expand_home("~"), home);
        assert_eq!(expand_home("~other/x"), "~other/x");
        assert_eq!(expand_home("/srv/git"), "/srv/git");
    }

    #[test]
    fn detects_unsafe_git_config_sections() {
        assert!(has_unsafe_config("[core]\n\tbare = false\n[filter \"lfs\"]\n\tclean = evil\n"));
        assert!(has_unsafe_config("  [includeIf \"gitdir:~/\"]\n\tpath = /tmp/x\n"));
        assert!(!has_unsafe_config("[core]\n\tbare = false\n[remote \"origin\"]\n\turl = https://example.com/a.git\n"));
    }
}
