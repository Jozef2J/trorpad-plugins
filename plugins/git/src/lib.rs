use trorpad_plugin::{Answer, Plugin, Value, host, json, ui};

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
pub struct Pull {
    pub number: u64,
    pub title: String,
    pub branch: String,
    pub sha: String,
    pub checks: String,
}

fn summary(states: &[&str]) -> String {
    if states.is_empty() {
        String::new()
    } else if states.iter().any(|s| {
        matches!(
            *s,
            "failure" | "failed" | "timed_out" | "cancelled" | "action_required"
        )
    }) {
        "✗".into()
    } else if states
        .iter()
        .all(|s| matches!(*s, "success" | "neutral" | "skipped"))
    {
        "✓".into()
    } else {
        "…".into()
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

#[derive(Default)]
struct Panel {
    status: Status,
    branches: Vec<String>,
    log: Vec<(String, String, String, String)>,
    forge: Option<Forge>,
    pulls: Vec<Pull>,
    problem: Option<String>,
    notice: String,
    open: bool,
    busy: String,
    commits: u64,
    api: u32,
    pending_merge: Option<usize>,
}

trorpad_plugin::export!(Panel);

fn git(args: &[&str]) -> Result<String, String> {
    let out = host::git(args)?;
    if out.code == 0 {
        Ok(out.stdout)
    } else {
        let text = if out.stderr.trim().is_empty() {
            out.stdout
        } else {
            out.stderr
        };
        Err(text.trim().to_owned())
    }
}

fn call(method: &str, params: Value) -> Result<(), String> {
    trorpad_plugin::request(method, params).map(|_| ())
}

impl Panel {
    fn api(&self, method: &str, url: &str, body: Option<&Value>) -> Result<Value, String> {
        let (auth, token) = match &self.forge {
            Some(Forge::GitHub { .. }) => ("Authorization", "Bearer {secret:github_token}"),
            Some(Forge::GitLab { .. }) => ("PRIVATE-TOKEN", "{secret:gitlab_token}"),
            None => return Err("нет репозитория GitHub или GitLab".into()),
        };
        let key = if matches!(self.forge, Some(Forge::GitHub { .. })) {
            "github_token"
        } else {
            "gitlab_token"
        };
        let mut headers = vec![
            ("Accept", "application/json"),
            ("Content-Type", "application/json"),
        ];
        if host::setting::<bool>(key).unwrap_or(false) {
            headers.push((auth, token));
        }
        let text = body.map(Value::to_string);
        let response = host::http_timeout(method, url, &headers, text.as_deref(), 60)?;
        let value: Value = serde_json::from_str(&response.body).unwrap_or(Value::Null);
        if response.status >= 400 {
            let message = value
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| response.body.chars().take(200).collect());
            let hint = if response.status == 401 || response.status == 403 || response.status == 404
            {
                " — проверьте токен в «Плагины → Git → Настройки…»"
            } else {
                ""
            };
            return Err(format!("{} {message}{hint}", response.status));
        }
        Ok(value)
    }

    fn refresh_local(&mut self) {
        self.problem = None;
        match git(&["status", "--porcelain=v1", "-b", "-z"]) {
            Ok(raw) => self.status = status(&raw),
            Err(e) => {
                self.status = Status::default();
                self.problem = Some(if e.contains("not a git repository") {
                    "Папка проекта не является репозиторием Git.".into()
                } else {
                    e
                });
                return;
            }
        }
        self.branches = git(&["branch", "--format=%(refname:short)"])
            .map(|t| t.lines().map(str::to_owned).collect())
            .unwrap_or_default();
        self.log = git(&[
            "log",
            "--date=format:%d.%m %H:%M",
            "--format=%h%x09%s%x09%cd%x09%an",
            "-30",
        ])
        .map(|t| {
            t.lines()
                .map(|l| {
                    let mut f = l.splitn(4, '\t').map(str::to_owned);
                    (
                        f.next().unwrap_or_default(),
                        f.next().unwrap_or_default(),
                        f.next().unwrap_or_default(),
                        f.next().unwrap_or_default(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
        let sync = match (self.status.ahead, self.status.behind) {
            (0, 0) => String::new(),
            (a, 0) => format!(" ↑{a}"),
            (0, b) => format!(" ↓{b}"),
            (a, b) => format!(" ↓{b} ↑{a}"),
        };
        let _ = call(
            "status",
            json!({"text": format!("{}{sync}", self.status.branch), "tip": "Git: переключить ветку", "icon": "branch"}),
        );
        let gitlab: String = host::setting("gitlab_url").unwrap_or_default();
        self.forge = git(&["remote", "get-url", "origin"])
            .ok()
            .and_then(|url| forge(&url, &gitlab));
    }

    fn refresh_pulls(&mut self) {
        self.pulls.clear();
        let result = match self.forge.clone() {
            Some(Forge::GitHub { repo }) => self.github_pulls(&repo),
            Some(Forge::GitLab { base, project }) => self.gitlab_pulls(&base, &project),
            None => Ok(Vec::new()),
        };
        match result {
            Ok(pulls) => self.pulls = pulls,
            Err(e) => self.notice = format!("Запросы на слияние: {e}"),
        }
    }

    fn github_pulls(&self, repo: &str) -> Result<Vec<Pull>, String> {
        let list = self.api(
            "GET",
            &format!("https://api.github.com/repos/{repo}/pulls?state=open&per_page=30"),
            None,
        )?;
        let mut out = Vec::new();
        for (i, item) in list.as_array().into_iter().flatten().enumerate() {
            let sha = item["head"]["sha"].as_str().unwrap_or_default().to_owned();
            let checks = if i < 10 {
                self.api(
                    "GET",
                    &format!("https://api.github.com/repos/{repo}/commits/{sha}/check-runs"),
                    None,
                )
                .map(|v| {
                    let states: Vec<&str> = v["check_runs"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|r| r["conclusion"].as_str().unwrap_or("pending"))
                        .collect();
                    summary(&states)
                })
                .unwrap_or_default()
            } else {
                String::new()
            };
            out.push(Pull {
                number: item["number"].as_u64().unwrap_or(0),
                title: item["title"].as_str().unwrap_or_default().to_owned(),
                branch: item["head"]["ref"].as_str().unwrap_or_default().to_owned(),
                sha,
                checks,
            });
        }
        Ok(out)
    }

    fn gitlab_pulls(&self, base: &str, project: &str) -> Result<Vec<Pull>, String> {
        let list = self.api(
            "GET",
            &format!("{base}/projects/{project}/merge_requests?state=opened&per_page=30"),
            None,
        )?;
        let mut out = Vec::new();
        for (i, item) in list.as_array().into_iter().flatten().enumerate() {
            let number = item["iid"].as_u64().unwrap_or(0);
            let checks = if i < 10 {
                self.api(
                    "GET",
                    &format!("{base}/projects/{project}/merge_requests/{number}"),
                    None,
                )
                .map(|v| {
                    summary(
                        &v["head_pipeline"]["status"]
                            .as_str()
                            .into_iter()
                            .collect::<Vec<_>>(),
                    )
                })
                .unwrap_or_default()
            } else {
                String::new()
            };
            out.push(Pull {
                number,
                title: item["title"].as_str().unwrap_or_default().to_owned(),
                branch: item["source_branch"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                sha: item["sha"].as_str().unwrap_or_default().to_owned(),
                checks,
            });
        }
        Ok(out)
    }

    fn merge(&mut self, index: usize) -> Result<(), String> {
        let pull = self.pulls.get(index).cloned().ok_or("запрос не выбран")?;
        match self.forge.clone() {
            Some(Forge::GitHub { repo }) => {
                self.api(
                    "PUT",
                    &format!(
                        "https://api.github.com/repos/{repo}/pulls/{}/merge",
                        pull.number
                    ),
                    Some(&json!({"sha": pull.sha})),
                )?;
            }
            Some(Forge::GitLab { base, project }) => {
                self.api(
                    "PUT",
                    &format!(
                        "{base}/projects/{project}/merge_requests/{}/merge",
                        pull.number
                    ),
                    Some(&json!({})),
                )?;
            }
            None => return Err("нет репозитория GitHub или GitLab".into()),
        }
        self.notice = format!("Запрос #{} слит", pull.number);
        self.refresh_pulls();
        Ok(())
    }

    fn create_pull(&mut self, title: &str) -> Result<(), String> {
        let branch = self.status.branch.clone();
        let number = match self.forge.clone() {
            Some(Forge::GitHub { repo }) => {
                let info =
                    self.api("GET", &format!("https://api.github.com/repos/{repo}"), None)?;
                let base = info["default_branch"].as_str().unwrap_or("main").to_owned();
                if base == branch {
                    return Err(format!(
                        "вы на основной ветке {base}: создайте отдельную ветку"
                    ));
                }
                let made = self.api(
                    "POST",
                    &format!("https://api.github.com/repos/{repo}/pulls"),
                    Some(&json!({"title": title, "head": branch, "base": base})),
                )?;
                made["number"].as_u64().unwrap_or(0)
            }
            Some(Forge::GitLab { base, project }) => {
                let info = self.api("GET", &format!("{base}/projects/{project}"), None)?;
                let target = info["default_branch"].as_str().unwrap_or("main").to_owned();
                if target == branch {
                    return Err(format!(
                        "вы на основной ветке {target}: создайте отдельную ветку"
                    ));
                }
                let made = self.api(
                    "POST",
                    &format!("{base}/projects/{project}/merge_requests"),
                    Some(
                        &json!({"title": title, "source_branch": branch, "target_branch": target}),
                    ),
                )?;
                made["iid"].as_u64().unwrap_or(0)
            }
            None => return Err("нет репозитория GitHub или GitLab".into()),
        };
        self.notice = format!("Создан запрос #{number}");
        self.refresh_pulls();
        Ok(())
    }

    fn gutter(&self) -> Result<(), String> {
        if !host::setting::<bool>("gutter").unwrap_or(true) {
            return host::clear_decorations("git");
        }
        let path = host::info().ok().and_then(|i| i.path).unwrap_or_default();
        if path.is_empty() || path.contains("://") {
            return host::clear_decorations("git");
        }
        let Ok(diff) = git(&["diff", "-U0", "--no-color", "HEAD", "--", &path]) else {
            return host::clear_decorations("git");
        };
        let items: Vec<host::Decoration> = hunks(&diff)
            .into_iter()
            .flat_map(|m| match m {
                Mark::Added(start, count) => (start..start + count)
                    .map(|l| {
                        host::Decoration::gutter(l)
                            .color("#3fb950")
                            .message("Добавлено")
                    })
                    .collect::<Vec<_>>(),
                Mark::Changed(start, count) => (start..start + count)
                    .map(|l| {
                        host::Decoration::gutter(l)
                            .color("#d29922")
                            .message("Изменено")
                    })
                    .collect(),
                Mark::Removed(line, count) => vec![
                    host::Decoration::gutter(line)
                        .color("#f85149")
                        .message(&format!("Удалено строк: {count}")),
                ],
            })
            .take(5000)
            .collect();
        host::decorate("git", &items)
    }

    fn spec(&self) -> Value {
        if let Some(problem) = &self.problem {
            return json!({"type": "scm", "problem": problem, "problem_actions": [{"id": "refresh", "label": "Обновить"}]});
        }
        let files = |list: &[Change]| -> Vec<Value> {
            list.iter()
                .map(|c| json!({"path": c.path, "status": c.code.to_string()}))
                .collect()
        };
        let staged_empty = self.status.staged.is_empty();
        let commit_label = if staged_empty && !self.status.changed.is_empty() {
            "Зафиксировать всё"
        } else {
            "Зафиксировать"
        };
        let mut sections = vec![json!({
            "id": "log",
            "title": "Журнал",
            "empty": "Коммитов пока нет",
            "items": self.log.iter().enumerate().map(|(i, (hash, subject, date, author))| json!({
                "id": hash,
                "label": subject,
                "note": date,
                "tip": format!("{hash} · {author}"),
                "state": if i == 0 { "head" } else { "" },
            })).collect::<Vec<_>>(),
        })];
        if let Some(forge) = &self.forge {
            let name = match forge {
                Forge::GitHub { .. } => "GitHub",
                Forge::GitLab { .. } => "GitLab",
            };
            sections.push(json!({
                "id": "pulls",
                "title": format!("Запросы на слияние · {name}"),
                "count": self.pulls.len(),
                "empty": "Открытых запросов нет",
                "items": self.pulls.iter().map(|p| json!({
                    "id": p.number.to_string(),
                    "label": format!("#{} {}", p.number, p.title),
                    "note": p.branch,
                    "state": match p.checks.as_str() { "✓" => "ok", "✗" => "fail", "…" => "pending", _ => "" },
                    "tip": "Нажмите, чтобы слить",
                })).collect::<Vec<_>>(),
                "actions": [{"id": "pulls_refresh", "label": "Обновить"}, {"id": "new_pull", "label": "Создать…"}],
            }));
        }
        json!({
            "type": "scm",
            "branch": self.status.branch,
            "branches": self.branches,
            "ahead": self.status.ahead,
            "behind": self.status.behind,
            "busy": self.busy,
            "placeholder": "Сообщение коммита (Ctrl+Enter)",
            "commit_label": commit_label,
            "commit_menu": [
                {"id": "commit_push", "label": "Зафиксировать и отправить"},
                {"id": "amend", "label": "Изменить последний коммит"},
            ],
            "commits": self.commits,
            "groups": [
                {"id": "staged", "title": "Подготовлено", "files": files(&self.status.staged)},
                {"id": "changes", "title": "Изменения", "empty": "Нет изменений", "files": files(&self.status.changed)},
            ],
            "sections": sections,
            "menu": [
                {"id": "fetch", "label": "Получить сведения с сервера (fetch)"},
                {"id": "stash", "label": "Спрятать изменения (stash)"},
                {"id": "stash_pop", "label": "Вернуть спрятанные изменения"},
                {"id": "new_branch", "label": "Новая ветка…"},
            ],
            "notice": self.notice,
        })
    }

    fn show(&mut self) -> Result<(), String> {
        if self.api == 0 {
            self.api = trorpad_plugin::request("api", json!({}))
                .ok()
                .and_then(|v| v.as_u64())
                .unwrap_or(1) as u32;
        }
        if self.api < 5 {
            return host::panel(
                "git",
                ui::column(vec![ui::text(
                    "Эта версия плагина Git работает в TrorPad 0.38 и новее. Обновите программу: Справка → Проверить обновления.",
                )]),
            );
        }
        host::panel("git", self.spec())
    }

    fn act(&mut self, result: Result<(), String>) -> Result<(), String> {
        self.busy.clear();
        if let Err(e) = result {
            self.notice = e
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(300)
                .collect();
        }
        self.refresh_local();
        let _ = self.gutter();
        self.show()
    }

    fn run(&mut self, why: &str, args: &[&str]) -> Result<(), String> {
        host::because(why);
        git(args).map(|_| ())
    }

    fn working(&mut self, what: &str) {
        self.busy = what.to_owned();
        let _ = self.show();
    }

    fn commit(&mut self, message: &str, action: &str) -> Result<(), String> {
        let amend = action == "amend";
        if message.trim().is_empty() && !amend {
            return Err("Напишите сообщение коммита".into());
        }
        if self.status.staged.is_empty() && !amend {
            if self.status.changed.is_empty() {
                return Err("Нет изменений для коммита".into());
            }
            git(&["add", "-A"])?;
        }
        self.working("commit");
        let mut args = vec!["commit"];
        if amend {
            args.push("--amend");
            if message.trim().is_empty() {
                args.push("--no-edit");
            }
        }
        if !message.trim().is_empty() {
            args.extend(["-m", message.trim()]);
        }
        let why = if amend {
            "изменить последний коммит"
        } else {
            "зафиксировать изменения"
        };
        self.run(why, &args)?;
        self.commits += 1;
        if action == "commit_push" {
            self.refresh_local();
            return self.push();
        }
        Ok(())
    }

    fn push(&mut self) -> Result<(), String> {
        self.working("push");
        let branch = self.status.branch.clone();
        if self.status.upstream {
            self.run("отправить коммиты на сервер", &["push"])
        } else {
            self.run(
                "отправить новую ветку на сервер",
                &["push", "-u", "origin", &branch],
            )
        }
    }

    fn diff(&self, path: &str, staged: bool) -> Result<(), String> {
        let mut args = vec!["diff", "--no-color"];
        if staged {
            args.push("--cached");
        }
        args.extend(["--", path]);
        let mut text = git(&args)?;
        if text.trim().is_empty() {
            text = git(&["diff", "--no-color", "--no-index", "--", "/dev/null", path])
                .or_else(|e| {
                    if e.is_empty() {
                        Ok(String::new())
                    } else {
                        Err(e)
                    }
                })
                .unwrap_or_default();
        }
        let name = path.rsplit('/').next().unwrap_or(path);
        host::open_tab(&format!("{name}.diff"), &text)
    }

    fn current_hunks(&self) -> Vec<Hunk> {
        let path = host::info().ok().and_then(|i| i.path).unwrap_or_default();
        if path.is_empty() || path.contains("://") {
            return Vec::new();
        }
        git(&["diff", "-U0", "--no-color", "HEAD", "--", &path])
            .map(|d| parse_hunks(&d))
            .unwrap_or_default()
    }
}

impl Plugin for Panel {
    fn command(&mut self, _id: &str) -> Result<(), String> {
        host::show_panel("git")?;
        self.open = true;
        self.refresh_local();
        self.refresh_pulls();
        let _ = self.gutter();
        self.show()
    }

    fn event(&mut self, name: &str, params: &Value) -> Result<(), String> {
        match name {
            "status" => {
                self.refresh_local();
                let mut items = self.branches.clone();
                items.push("Новая ветка…".into());
                return host::pick(
                    "switch",
                    &format!("Ветка (сейчас {})", self.status.branch),
                    &items,
                );
            }
            "gutter" => {
                let line = params["line"].as_u64().unwrap_or(0) as usize;
                let hunks = self.current_hunks();
                let Some(hunk) = hunk_at(&hunks, line) else {
                    return Ok(());
                };
                let mut text = String::new();
                for l in &hunk.old {
                    text.push_str(&format!("-{l}\n"));
                }
                for l in &hunk.new {
                    text.push_str(&format!("+{l}\n"));
                }
                let title = if hunk.new.is_empty() {
                    format!(
                        "Удалено строк: {} (было с {} строки)",
                        hunk.old.len(),
                        hunk.old_start
                    )
                } else if hunk.old.is_empty() {
                    format!("Добавлено строк: {}", hunk.new.len())
                } else if hunk.new.len() == 1 {
                    format!("Изменена строка {}", hunk.new_start)
                } else {
                    format!(
                        "Изменено: строки {}–{}",
                        hunk.new_start,
                        hunk.new_start + hunk.new.len() - 1
                    )
                };
                return call(
                    "peek",
                    json!({"title": title, "text": text, "diff": true, "actions": [{"id": "revert", "label": "Отменить изменение"}]}),
                );
            }
            "peek" => {
                if params["id"] == "revert" {
                    let line = params["line"].as_u64().unwrap_or(0) as usize;
                    let hunks = self.current_hunks();
                    if let Some(hunk) = hunk_at(&hunks, line) {
                        let (start, end, text) = revert(&host::text()?, hunk);
                        host::replace(start, end, &text)?;
                    }
                }
                return Ok(());
            }
            _ => {}
        }
        let _ = self.gutter();
        if self.open && name == "saved" {
            self.refresh_local();
            return self.show();
        }
        Ok(())
    }

    fn panel_open(&mut self, _panel: &str) -> Result<(), String> {
        self.open = true;
        self.notice.clear();
        self.refresh_local();
        let _ = self.show();
        self.refresh_pulls();
        self.show()
    }

    fn panel_event(&mut self, _panel: &str, id: &str, value: &Value) -> Result<(), String> {
        let field = |k: &str| value[k].as_str().unwrap_or_default().to_owned();
        let path = field("path");
        let staged = value["staged"].as_bool().unwrap_or(false);
        self.notice.clear();
        let result = match id {
            "refresh" => {
                self.working("refresh");
                self.refresh_local();
                self.refresh_pulls();
                Ok(())
            }
            "pull" => {
                self.working("pull");
                self.run("получить изменения с сервера", &["pull"])
            }
            "push" => self.push(),
            "branch" => {
                let target = field("name");
                if target.is_empty() || target == self.status.branch {
                    return Ok(());
                }
                self.run("переключиться на другую ветку", &["switch", &target])
            }
            "new_branch" => return host::prompt("new_branch", "Новая ветка", ""),
            "menu" => match field("id").as_str() {
                "refresh" => {
                    self.refresh_local();
                    Ok(())
                }
                "fetch" => {
                    self.working("pull");
                    self.run(
                        "получить сведения с сервера",
                        &["fetch", "--all", "--prune"],
                    )
                }
                "stash" => self.run(
                    "спрятать незафиксированные изменения",
                    &["stash", "push", "-u"],
                ),
                "stash_pop" => self.run("вернуть спрятанные изменения", &["stash", "pop"]),
                "new_branch" => return host::prompt("new_branch", "Новая ветка", ""),
                _ => Ok(()),
            },
            "commit" => {
                let message = field("message");
                let action = field("action");
                self.commit(&message, &action)
            }
            "stage" => git(&["add", "--", &path]).map(|_| ()),
            "unstage" => git(&["restore", "--staged", "--", &path]).map(|_| ()),
            "discard" => {
                let untracked = self
                    .status
                    .changed
                    .iter()
                    .any(|c| c.path == path && c.code == 'U');
                if untracked {
                    self.run(
                        "удалить новый файл, он не сохранён в Git",
                        &["clean", "-f", "--", &path],
                    )
                } else {
                    self.run(
                        "вернуть файл к последней сохранённой версии, правки будут потеряны",
                        &["restore", "--", &path],
                    )
                }
            }
            "stage_all" => git(&["add", "-A"]).map(|_| ()),
            "unstage_all" => git(&["restore", "--staged", "--", "."]).map(|_| ()),
            "discard_all" => self.run(
                "отменить все незафиксированные изменения в отслеживаемых файлах",
                &["restore", "--", "."],
            ),
            "open" => return call("open_file", json!({"path": path})),
            "diff" => return self.diff(&path, staged),
            "item" => {
                let item = field("id");
                if field("section") == "log" {
                    let text = git(&["show", "--stat", "--patch", "--no-color", &item])?;
                    return host::open_tab(&format!("{item}.diff"), &text);
                }
                let number: u64 = item.parse().unwrap_or(0);
                let Some(index) = self.pulls.iter().position(|p| p.number == number) else {
                    return Ok(());
                };
                let pull = &self.pulls[index];
                let title = format!("Слить #{} «{}» ({})?", pull.number, pull.title, pull.branch);
                self.pending_merge = Some(index);
                return host::pick("merge", &title, &["Слить", "Отмена"]);
            }
            "section_action" => match field("id").as_str() {
                "pulls_refresh" => {
                    self.refresh_pulls();
                    Ok(())
                }
                "new_pull" => {
                    return host::prompt(
                        "new_pull",
                        "Заголовок запроса на слияние",
                        &self.log.first().map(|l| l.1.clone()).unwrap_or_default(),
                    );
                }
                _ => Ok(()),
            },
            _ => return Ok(()),
        };
        self.act(result)
    }

    fn answer(&mut self, id: &str, answer: Answer) -> Result<(), String> {
        let result = match id {
            "switch" => match answer.index {
                Some(i) if i == self.branches.len() => {
                    return host::prompt("new_branch", "Новая ветка", "");
                }
                Some(i) => match self.branches.get(i).cloned() {
                    Some(name) if name != self.status.branch => {
                        self.run("переключиться на другую ветку", &["switch", &name])
                    }
                    _ => Ok(()),
                },
                None => Ok(()),
            },
            "new_branch" if !answer.value.trim().is_empty() => {
                let name = answer.value.trim().to_owned();
                self.run("создать ветку и перейти на неё", &["switch", "-c", &name])
            }
            "merge" if answer.index == Some(0) => {
                self.pending_merge.take().map_or(Ok(()), |i| self.merge(i))
            }
            "new_pull" if !answer.value.trim().is_empty() => self.create_pull(answer.value.trim()),
            _ => Ok(()),
        };
        self.act(result)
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

    #[test]
    fn checks_summary() {
        assert_eq!(summary(&[]), "");
        assert_eq!(summary(&["success", "skipped"]), "✓");
        assert_eq!(summary(&["success", "failure"]), "✗");
        assert_eq!(summary(&["success", "pending"]), "…");
        assert_eq!(summary(&["failed"]), "✗");
    }
}
