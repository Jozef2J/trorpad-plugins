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

#[derive(Default)]
struct Panel {
    status: Status,
    branches: Vec<String>,
    log: Vec<(String, String)>,
    message: String,
    picked: Option<usize>,
    picked_staged: Option<usize>,
    picked_pull: Option<usize>,
    forge: Option<Forge>,
    pulls: Vec<Pull>,
    problem: Option<String>,
    notice: String,
    open: bool,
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

fn mark(change: &Change) -> String {
    let code = match change.code {
        'M' => "изм",
        'A' => "нов",
        'D' => "удал",
        'R' => "перим",
        'U' => "нов",
        _ => "?",
    };
    format!("{code}  {}", change.path)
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
        self.log = git(&["log", "--format=%h%x09%s", "-30"])
            .map(|t| {
                t.lines()
                    .filter_map(|l| l.split_once('\t'))
                    .map(|(h, s)| (h.to_owned(), s.to_owned()))
                    .collect()
            })
            .unwrap_or_default();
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

    fn show(&mut self) -> Result<(), String> {
        let mut items = Vec::new();
        if let Some(problem) = &self.problem {
            items.push(ui::text(problem));
            items.push(ui::button("refresh", "Обновить"));
            return host::panel("git", ui::column(items));
        }
        let s = &self.status;
        let mut sync = String::new();
        if s.behind > 0 {
            sync.push_str(&format!("↓{} ", s.behind));
        }
        if s.ahead > 0 {
            sync.push_str(&format!("↑{}", s.ahead));
        }
        if !s.upstream {
            sync = "не отправлена".into();
        }
        items.push(ui::row(vec![
            ui::select("branch", &s.branch, &self.branches),
            ui::button("new_branch", "Новая…"),
        ]));
        if !sync.trim().is_empty() {
            items.push(ui::small(sync.trim()));
        }
        items.push(ui::row(vec![
            ui::button("refresh", "Обновить"),
            ui::button("pull", "Получить"),
            ui::button("push", "Отправить"),
        ]));
        if !self.notice.is_empty() {
            items.push(ui::small(&self.notice));
        }
        items.push(ui::separator());
        items.push(ui::strong(&format!("Изменения ({})", s.changed.len())));
        if !s.changed.is_empty() {
            let rows: Vec<String> = s.changed.iter().map(mark).collect();
            items.push(ui::list("changed", &rows, self.picked));
            items.push(ui::row(vec![
                ui::button("stage", "Подготовить"),
                ui::button("stage_all", "Всё"),
                ui::button("diff", "Сравнить"),
                ui::button("discard", "Отменить…"),
            ]));
        }
        items.push(ui::strong(&format!("Подготовлено ({})", s.staged.len())));
        if !s.staged.is_empty() {
            let rows: Vec<String> = s.staged.iter().map(mark).collect();
            items.push(ui::list("staged", &rows, self.picked_staged));
            items.push(ui::row(vec![
                ui::button("unstage", "Убрать"),
                ui::button("diff_staged", "Сравнить"),
            ]));
        }
        items.push(ui::small("Сообщение коммита"));
        items.push(ui::multiline("message", &self.message));
        items.push(ui::primary("commit", "Зафиксировать"));
        if self.forge.is_some() {
            items.push(ui::separator());
            let name = if matches!(self.forge, Some(Forge::GitHub { .. })) {
                "GitHub"
            } else {
                "GitLab"
            };
            items.push(ui::strong(&format!("Запросы на слияние · {name}")));
            if self.pulls.is_empty() {
                items.push(ui::small("Открытых запросов нет"));
            } else {
                let rows: Vec<String> = self
                    .pulls
                    .iter()
                    .map(|p| format!("#{} {} {}  ({})", p.number, p.checks, p.title, p.branch))
                    .collect();
                items.push(ui::list("pulls", &rows, self.picked_pull));
            }
            items.push(ui::row(vec![
                ui::button("pulls_refresh", "Обновить"),
                ui::button("merge", "Слить…"),
                ui::button("new_pull", "Создать…"),
            ]));
        }
        if !self.log.is_empty() {
            items.push(ui::separator());
            items.push(ui::strong("Журнал"));
            let rows: Vec<String> = self.log.iter().map(|(h, s)| format!("{h}  {s}")).collect();
            items.push(ui::list("log", &rows, None));
        }
        host::panel("git", ui::column(items))
    }

    fn act(&mut self, result: Result<(), String>) -> Result<(), String> {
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

    fn event(&mut self, name: &str, _params: &Value) -> Result<(), String> {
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
        self.refresh_pulls();
        self.show()
    }

    fn panel_event(&mut self, _panel: &str, id: &str, value: &Value) -> Result<(), String> {
        let index = value
            .get("index")
            .and_then(Value::as_u64)
            .map(|i| i as usize);
        let open = value.get("open").and_then(Value::as_bool).unwrap_or(false);
        self.notice.clear();
        let picked_path = |list: &[Change], at: Option<usize>| {
            at.and_then(|i| list.get(i)).map(|c| c.path.clone())
        };
        let result = match id {
            "refresh" => {
                self.refresh_local();
                self.refresh_pulls();
                Ok(())
            }
            "pulls_refresh" => {
                self.refresh_pulls();
                Ok(())
            }
            "message" => {
                self.message = value.as_str().unwrap_or_default().to_owned();
                return Ok(());
            }
            "changed" => {
                self.picked = index;
                if open {
                    return self.panel_event("git", "diff", &Value::Null);
                }
                return self.show();
            }
            "staged" => {
                self.picked_staged = index;
                if open {
                    return self.panel_event("git", "diff_staged", &Value::Null);
                }
                return self.show();
            }
            "pulls" => {
                self.picked_pull = index;
                return self.show();
            }
            "log" => {
                if open && let Some((hash, _)) = index.and_then(|i| self.log.get(i)) {
                    let hash = hash.clone();
                    let text = git(&["show", "--stat", "--patch", "--no-color", &hash])?;
                    return host::open_tab(&format!("{hash}.diff"), &text);
                }
                return Ok(());
            }
            "diff" | "diff_staged" => {
                let staged = id == "diff_staged";
                let path = if staged {
                    picked_path(&self.status.staged, self.picked_staged)
                } else {
                    picked_path(&self.status.changed, self.picked)
                };
                let Some(path) = path else {
                    self.notice = "Выберите файл в списке".into();
                    return self.show();
                };
                let mut args = vec!["diff", "--no-color"];
                if staged {
                    args.push("--cached");
                }
                args.extend(["--", path.as_str()]);
                let text = git(&args)?;
                let text = if text.trim().is_empty() {
                    host::read_file(&path).unwrap_or_default()
                } else {
                    text
                };
                let name = path.rsplit('/').next().unwrap_or(&path);
                return host::open_tab(&format!("{name}.diff"), &text);
            }
            "stage" => match picked_path(&self.status.changed, self.picked) {
                Some(path) => git(&["add", "--", &path]).map(|_| ()),
                None => Err("Выберите файл в списке".into()),
            },
            "stage_all" => git(&["add", "-A"]).map(|_| ()),
            "unstage" => match picked_path(&self.status.staged, self.picked_staged) {
                Some(path) => git(&["restore", "--staged", "--", &path]).map(|_| ()),
                None => Err("Выберите файл в списке".into()),
            },
            "discard" => match picked_path(&self.status.changed, self.picked) {
                Some(path) => self.run(
                    "вернуть файл к последней сохранённой версии, правки будут потеряны",
                    &["restore", "--", &path],
                ),
                None => Err("Выберите файл в списке".into()),
            },
            "commit" => {
                if self.message.trim().is_empty() {
                    Err("Напишите сообщение коммита".into())
                } else if self.status.staged.is_empty() {
                    Err("Нет подготовленных файлов: нажмите «Подготовить» или «Всё»".into())
                } else {
                    let message = self.message.clone();
                    let done = self.run(
                        "зафиксировать подготовленные изменения",
                        &["commit", "-m", &message],
                    );
                    if done.is_ok() {
                        self.message.clear();
                    }
                    done
                }
            }
            "pull" => self.run("получить изменения с сервера", &["pull"]),
            "push" => {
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
            "branch" => {
                let target = value.as_str().unwrap_or_default().to_owned();
                if target.is_empty() || target == self.status.branch {
                    return Ok(());
                }
                self.run("переключиться на другую ветку", &["switch", &target])
            }
            "new_branch" => return host::prompt("new_branch", "Новая ветка", ""),
            "merge" => {
                let Some(pull) = self.picked_pull.and_then(|i| self.pulls.get(i)) else {
                    self.notice = "Выберите запрос в списке".into();
                    return self.show();
                };
                let title = format!("Слить #{} «{}» ({})?", pull.number, pull.title, pull.branch);
                return host::pick("merge", &title, &["Слить", "Отмена"]);
            }
            "new_pull" => {
                return host::prompt(
                    "new_pull",
                    "Заголовок запроса на слияние",
                    &self.log.first().map(|l| l.1.clone()).unwrap_or_default(),
                );
            }
            _ => return Ok(()),
        };
        self.act(result)
    }

    fn answer(&mut self, id: &str, answer: Answer) -> Result<(), String> {
        let result = match id {
            "new_branch" if !answer.value.trim().is_empty() => {
                let name = answer.value.trim().to_owned();
                self.run("создать ветку и перейти на неё", &["switch", "-c", &name])
            }
            "merge" if answer.index == Some(0) => {
                self.picked_pull.map_or(Ok(()), |i| self.merge(i))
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
    fn checks_summary() {
        assert_eq!(summary(&[]), "");
        assert_eq!(summary(&["success", "skipped"]), "✓");
        assert_eq!(summary(&["success", "failure"]), "✗");
        assert_eq!(summary(&["success", "pending"]), "…");
        assert_eq!(summary(&["failed"]), "✗");
    }
}
