mod forge;
mod pages;
mod panel;

pub use forge::{Kind, Repo, Site};
pub use pages::{Item, Pull};

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub code: char,
    pub path: String,
}

#[derive(Debug, Default, PartialEq)]
pub struct Status {
    pub branch: String,
    pub upstream: bool,
    pub ahead: u32,
    pub behind: u32,
    pub staged: Vec<Change>,
    pub changed: Vec<Change>,
    pub conflicts: Vec<Change>,
}

pub fn status(raw: &str) -> Status {
    let mut out = Status::default();
    let mut parts = raw.split('\0').filter(|p| !p.is_empty());
    while let Some(part) = parts.next() {
        if let Some(head) = part.strip_prefix("## ") {
            let (names, counts) = head.split_once(" [").unwrap_or((head, ""));
            let (local, remote) = names.split_once("...").unwrap_or((names, ""));
            out.branch = local
                .strip_prefix("No commits yet on ")
                .unwrap_or(local)
                .to_owned();
            out.upstream = !remote.is_empty();
            for item in counts.trim_end_matches(']').split(", ") {
                if let Some(n) = item.strip_prefix("ahead ") {
                    out.ahead = n.parse().unwrap_or(0);
                }
                if let Some(n) = item.strip_prefix("behind ") {
                    out.behind = n.parse().unwrap_or(0);
                }
            }
            continue;
        }
        let mut chars = part.chars();
        let (Some(x), Some(y)) = (chars.next(), chars.next()) else {
            continue;
        };
        let path = part.get(3..).unwrap_or_default().to_owned();
        if x == 'R' || x == 'C' {
            parts.next();
        }
        if matches!((x,y), ('A','A') | ('D','D') | ('U',_) | (_, 'U')) {
            out.conflicts.push(Change { code: '!', path });
            continue;
        }
        if x == '?' {
            out.changed.push(Change { code: 'U', path });
            continue;
        }
        if x != ' ' {
            out.staged.push(Change {
                code: x,
                path: path.clone(),
            });
        }
        if y != ' ' {
            out.changed.push(Change { code: y, path });
        }
    }
    out
}

#[derive(Debug, PartialEq)]
pub enum Mark {
    Added(usize, usize),
    Changed(usize, usize),
    Removed(usize, usize),
}

pub fn hunks(diff: &str) -> Vec<Mark> {
    let mut out = Vec::new();
    for line in diff.lines().filter(|l| l.starts_with("@@ ")) {
        let mut fields = line.split_whitespace().skip(1);
        let (Some(old), Some(new)) = (fields.next(), fields.next()) else {
            continue;
        };
        let range = |text: &str| {
            let text = &text[1..];
            let (start, count) = text.split_once(',').unwrap_or((text, "1"));
            (
                start.parse::<usize>().unwrap_or(0),
                count.parse::<usize>().unwrap_or(0),
            )
        };
        let ((_, removed), (start, added)) = (range(old), range(new));
        out.push(match (removed, added) {
            (_, 0) => Mark::Removed(start.max(1), removed),
            (0, _) => Mark::Added(start, added),
            _ => Mark::Changed(start, added),
        });
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub enum Forge {
    GitHub { repo: String },
    GitLab { base: String, project: String },
}

pub fn forge(remote: &str, gitlab: &str) -> Option<Forge> {
    let remote = remote.trim();
    let (host, path) = if let Some(rest) = remote.split_once("://").map(|(_, r)| r) {
        let rest = rest.rsplit_once('@').map_or(rest, |(_, r)| r);
        rest.split_once('/')?
    } else {
        let rest = remote.rsplit_once('@').map_or(remote, |(_, r)| r);
        rest.split_once(':')?
    };
    let host = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
    let path = path.trim_matches('/').trim_end_matches(".git").to_owned();
    if path.split('/').count() < 2 {
        return None;
    }
    let gitlab_host = gitlab
        .trim()
        .split_once("://")
        .map_or(gitlab.trim(), |(_, r)| r)
        .trim_end_matches('/')
        .to_ascii_lowercase();
    if host == "github.com" {
        Some(Forge::GitHub { repo: path })
    } else if host == "gitlab.com" || (!gitlab_host.is_empty() && host == gitlab_host) {
        Some(Forge::GitLab {
            base: format!("https://{host}/api/v4"),
            project: path.replace('/', "%2F"),
        })
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hunk {
    pub old_start: usize,
    pub old: Vec<String>,
    pub new_start: usize,
    pub new: Vec<String>,
}

pub fn parse_hunks(diff: &str) -> Vec<Hunk> {
    let mut out: Vec<Hunk> = Vec::new();
    for line in diff.lines() {
        if line.starts_with("@@ ") {
            let mut fields = line.split_whitespace().skip(1);
            let (Some(old), Some(new)) = (fields.next(), fields.next()) else {
                continue;
            };
            let start = |text: &str| {
                text[1..]
                    .split(',')
                    .next()
                    .unwrap_or("0")
                    .parse::<usize>()
                    .unwrap_or(0)
            };
            out.push(Hunk {
                old_start: start(old),
                old: Vec::new(),
                new_start: start(new),
                new: Vec::new(),
            });
        } else if let Some(hunk) = out.last_mut() {
            if let Some(text) = line.strip_prefix('-').filter(|_| !line.starts_with("---")) {
                hunk.old.push(text.to_owned());
            } else if let Some(text) = line.strip_prefix('+').filter(|_| !line.starts_with("+++")) {
                hunk.new.push(text.to_owned());
            }
        }
    }
    out
}

pub fn hunk_at(hunks: &[Hunk], line: usize) -> Option<&Hunk> {
    hunks.iter().find(|h| {
        if h.new.is_empty() {
            h.new_start.max(1) == line
        } else {
            line >= h.new_start && line < h.new_start + h.new.len()
        }
    })
}

pub fn revert(text: &str, hunk: &Hunk) -> (usize, usize, String) {
    let mut starts = vec![0usize];
    for (i, ch) in text.chars().enumerate() {
        if ch == '\n' {
            starts.push(i + 1);
        }
    }
    let total = text.chars().count();
    let at = |line: usize| starts.get(line).copied().unwrap_or(total);
    let old: String = hunk.old.iter().map(|l| format!("{l}\n")).collect();
    if hunk.new.is_empty() {
        let pos = at(hunk.new_start);
        (pos, pos, old)
    } else {
        let from = at(hunk.new_start - 1);
        let to = at(hunk.new_start - 1 + hunk.new.len());
        (from, to, old)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_reads_branch_counts_and_both_lists() {
        let raw = "## main...origin/main [ahead 2, behind 1]\0M  staged.php\0 M changed.php\0MM both.css\0R  new.js\0old.js\0?? fresh.txt\0";
        let s = status(raw);
        assert_eq!(
            (s.branch.as_str(), s.upstream, s.ahead, s.behind),
            ("main", true, 2, 1)
        );
        let staged: Vec<_> = s.staged.iter().map(|c| (c.code, c.path.as_str())).collect();
        assert_eq!(
            staged,
            vec![('M', "staged.php"), ('M', "both.css"), ('R', "new.js")]
        );
        let changed: Vec<_> = s
            .changed
            .iter()
            .map(|c| (c.code, c.path.as_str()))
            .collect();
        assert_eq!(
            changed,
            vec![('M', "changed.php"), ('M', "both.css"), ('U', "fresh.txt")]
        );
        let fresh = status("## No commits yet on main\0");
        assert_eq!((fresh.branch.as_str(), fresh.upstream), ("main", false));
    }

    #[test]
    fn hunks_become_line_marks() {
        let diff = "@@ -3 +3 @@\n-a\n+b\n@@ -10,0 +11,2 @@\n+x\n+y\n@@ -20,3 +21,0 @@\n-z\n@@ -1,2 +0,0 @@\n";
        assert_eq!(
            hunks(diff),
            vec![
                Mark::Changed(3, 1),
                Mark::Added(11, 2),
                Mark::Removed(21, 3),
                Mark::Removed(1, 2)
            ]
        );
    }

    #[test]
    fn remotes_map_to_github_and_gitlab() {
        let gh = Some(Forge::GitHub {
            repo: "Jozef2J/tror".into(),
        });
        assert_eq!(forge("https://github.com/Jozef2J/tror.git", ""), gh);
        assert_eq!(forge("git@github.com:Jozef2J/tror.git", ""), gh);
        assert_eq!(forge("https://user:pw@github.com/Jozef2J/tror", ""), gh);
        assert_eq!(
            forge(
                "git@gitlab.firma.ru:web/shop/site.git",
                "https://gitlab.firma.ru/"
            ),
            Some(Forge::GitLab {
                base: "https://gitlab.firma.ru/api/v4".into(),
                project: "web%2Fshop%2Fsite".into()
            })
        );
        assert_eq!(
            forge("ssh://git@gitlab.com:2222/a/b.git", ""),
            Some(Forge::GitLab {
                base: "https://gitlab.com/api/v4".into(),
                project: "a%2Fb".into()
            })
        );
        assert_eq!(forge("https://bitbucket.org/a/b.git", ""), None);
        assert_eq!(forge("/srv/repo.git", ""), None);
    }

    #[test]
    fn hunks_can_be_reverted() {
        let diff = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -2 +2 @@\n-two\n+TWO\n@@ -4,0 +5,1 @@\n+new\n@@ -6,1 +6,0 @@\n-six\n";
        let hunks = parse_hunks(diff);
        assert_eq!(hunks.len(), 3);
        let text = "one\nTWO\nthree\nfour\nnew\nfive\n";
        let changed = hunk_at(&hunks, 2).unwrap();
        assert_eq!(revert(text, changed), (4, 8, "two\n".to_owned()));
        let added = hunk_at(&hunks, 5).unwrap();
        assert_eq!(revert(text, added), (19, 23, String::new()));
        let removed = hunk_at(&hunks, 6).unwrap();
        assert_eq!(revert(text, removed), (28, 28, "six\n".to_owned()));
        assert!(hunk_at(&hunks, 3).is_none());
    }
}
