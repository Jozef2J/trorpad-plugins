use std::collections::{BTreeMap, HashMap};

use crate::forge::{self, Kind, Repo, Site};
use crate::pages::{self, Item, Pull};
use crate::{Change, Forge, Hunk, Mark, Status, hunk_at, hunks, parse_hunks, revert, status};
use trorpad_plugin::{Answer, Plugin, Value, host, json, ui};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Screen {
    #[default]
    Connect,
    Repos,
    Repo,
    Remote,
}

#[derive(Default)]
struct Edit {
    site: Site,
    repo: Repo,
    branch: String,
    branches: Vec<String>,
    files: Vec<String>,
    modes: HashMap<String, String>,
    queue: BTreeMap<String, String>,
    sent: u64,
}

impl Edit {
    fn scheme(&self) -> &'static str {
        match self.site.kind {
            Kind::GitHub => "github",
            Kind::GitLab => "gitlab",
        }
    }

    fn prefix(&self) -> String {
        format!("{}://{}@{}/", self.scheme(), self.repo.id, self.branch)
    }
}

#[derive(Default)]
pub struct Panel {
    status: Status,
    branches: Vec<String>,
    log: Vec<(String, String, String, String)>,
    forge: Option<Forge>,
    problem: Option<String>,
    notice: String,
    open: bool,
    busy: String,
    commits: u64,
    api: u32,
    pending_merge: Option<usize>,
    pending_remove: Option<String>,
    screen: Screen,
    site: Site,
    choice: Kind,
    account: String,
    repos: Vec<Repo>,
    loaded: bool,
    filter: usize,
    selected: String,
    tab: String,
    closed: bool,
    card: String,
    pulls: Vec<Pull>,
    issues: Vec<Item>,
    runs: Vec<Item>,
    edit: Option<Edit>,
    git_version: String,
}

trorpad_plugin::export!(Panel);

fn call(method: &str, params: Value) -> Result<Value, String> {
    trorpad_plugin::request(method, params)
}

fn git_login(args: &[&str], login: Option<Value>) -> Result<String, String> {
    let mut params = json!({ "args": args });
    if let Some(login) = login {
        params["login"] = login;
    }
    let out = call("git", params)?;
    if out["code"].as_i64() == Some(0) {
        Ok(out["stdout"].as_str().unwrap_or_default().to_owned())
    } else {
        let stderr = out["stderr"].as_str().unwrap_or_default().trim();
        let text = if stderr.is_empty() {
            out["stdout"].as_str().unwrap_or_default().trim()
        } else {
            stderr
        };
        Err(text.to_owned())
    }
}

fn git(args: &[&str]) -> Result<String, String> {
    git_login(args, None)
}

#[derive(Debug, Clone, PartialEq)]
struct Account {
    slot: String,
    kind: Kind,
    web: String,
    login: String,
}

impl Account {
    fn site(&self) -> Site {
        let site = match self.kind {
            Kind::GitHub => Site::github(),
            Kind::GitLab => Site::gitlab(&self.web),
        };
        site.with_secret(&self.slot)
    }

    fn title(&self) -> String {
        if self.login.is_empty() {
            self.place()
        } else {
            format!("{} · {}", self.login, self.place())
        }
    }

    fn place(&self) -> String {
        let host = self
            .web
            .trim_start_matches("https://")
            .trim_start_matches("http://");
        match self.kind {
            Kind::GitHub => "GitHub".to_owned(),
            Kind::GitLab if host == "gitlab.com" => "GitLab".to_owned(),
            Kind::GitLab => host.to_owned(),
        }
    }

    fn to_value(&self) -> Value {
        json!({"slot": self.slot, "kind": self.kind.name(), "web": self.web, "login": self.login})
    }

    fn from_value(value: &Value) -> Option<Self> {
        let s = |k: &str| value[k].as_str().unwrap_or_default().to_owned();
        let slot = s("slot");
        (!slot.is_empty()).then(|| Account {
            slot,
            kind: if s("kind") == "GitLab" {
                Kind::GitLab
            } else {
                Kind::GitHub
            },
            web: s("web"),
            login: s("login"),
        })
    }
}

fn stored(slot: &str) -> bool {
    host::setting::<bool>(slot).unwrap_or(false)
}

fn accounts() -> Vec<Account> {
    let saved: Vec<Value> = host::storage_get("accounts")
        .ok()
        .flatten()
        .unwrap_or_default();
    let mut list: Vec<Account> = saved.iter().filter_map(Account::from_value).collect();
    for kind in [Kind::GitHub, Kind::GitLab] {
        if stored(kind.secret()) && !list.iter().any(|a| a.slot == kind.secret()) {
            let site = site_of(kind);
            list.push(Account {
                slot: kind.secret().into(),
                kind,
                web: site.web,
                login: String::new(),
            });
        }
    }
    list
}

fn save_accounts(list: &[Account]) {
    let values: Vec<Value> = list.iter().map(Account::to_value).collect();
    let _ = host::storage_set("accounts", &values);
}

const OFF: &str = "-";

fn signed_out() -> bool {
    host::storage_get::<String>("active")
        .ok()
        .flatten()
        .as_deref()
        == Some(OFF)
}

fn active_account() -> Option<Account> {
    if signed_out() {
        return None;
    }
    let list = accounts();
    let active: Option<String> = host::storage_get("active").ok().flatten();
    list.iter()
        .find(|a| Some(&a.slot) == active.as_ref() && stored(&a.slot))
        .or_else(|| list.iter().find(|a| stored(&a.slot)))
        .cloned()
}

fn any_token() -> bool {
    accounts().iter().any(|a| stored(&a.slot))
}

fn new_slot(kind: Kind) -> String {
    let used: Vec<String> = accounts().into_iter().map(|a| a.slot).collect();
    (1..)
        .map(|n| format!("{}:{n}", kind.secret()))
        .find(|slot| !used.contains(slot) && !stored(slot))
        .unwrap_or_else(|| kind.secret().into())
}

fn files_word(n: usize) -> &'static str {
    match (n % 10, n % 100) {
        (1, x) if x != 11 => "файл",
        (2..=4, x) if !(12..=14).contains(&x) => "файла",
        _ => "файлов",
    }
}

fn gitlab_address() -> String {
    host::storage_get::<String>("gitlab_url")
        .ok()
        .flatten()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| host::setting::<String>("gitlab_url").ok())
        .unwrap_or_else(|| "https://gitlab.com".into())
}

fn site_of(kind: Kind) -> Site {
    match kind {
        Kind::GitHub => Site::github(),
        Kind::GitLab => Site::gitlab(&gitlab_address()),
    }
}

fn token_for(site: Site) -> Site {
    if signed_out() {
        return site.with_secret("");
    }
    let list = accounts();
    let active: Option<String> = host::storage_get("active").ok().flatten();
    let fits = |a: &&Account| a.kind == site.kind && a.web == site.web && stored(&a.slot);
    match list
        .iter()
        .filter(fits)
        .find(|a| Some(&a.slot) == active.as_ref())
        .or_else(|| list.iter().find(fits))
    {
        Some(account) => site.with_secret(&account.slot),
        None => site,
    }
}

fn local_paths() -> BTreeMap<String, String> {
    host::storage_get("local")
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn remember_local(id: &str, path: &str) {
    let mut map = local_paths();
    if map.get(id).map(String::as_str) != Some(path) {
        map.insert(id.to_owned(), path.to_owned());
        let _ = host::storage_set("local", &map);
    }
}

fn forget_local(id: &str) {
    let mut map = local_paths();
    if map.remove(id).is_some() {
        let _ = host::storage_set("local", &map);
    }
}

impl Panel {
    fn local(&self) -> Option<(Site, Repo)> {
        match self.forge.clone()? {
            Forge::GitHub { repo } => Some((
                token_for(Site::github()),
                Repo {
                    name: repo.rsplit('/').next().unwrap_or(&repo).to_owned(),
                    project: repo.clone(),
                    id: repo,
                    ..Repo::default()
                },
            )),
            Forge::GitLab { base, project } => {
                let id = project.replace("%2F", "/");
                Some((
                    token_for(Site::gitlab(base.trim_end_matches("/api/v4"))),
                    Repo {
                        name: id.rsplit('/').next().unwrap_or(&id).to_owned(),
                        id,
                        project,
                        ..Repo::default()
                    },
                ))
            }
        }
    }

    fn login(&self) -> Option<Value> {
        let (site, _) = self.local()?;
        site.stored().then(|| site.login())
    }

    fn tabs_shown(&self) -> bool {
        self.local().is_some_and(|(site, _)| site.stored())
    }

    fn refresh_local(&mut self) {
        self.problem = None;
        match git(&["status", "--porcelain=v1", "-b", "-z"]) {
            Ok(raw) => self.status = status(&raw),
            Err(e) => {
                self.status = Status::default();
                self.forge = None;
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
        self.forge = git(&["remote", "get-url", "origin"])
            .ok()
            .and_then(|url| crate::forge(&url, &gitlab_address()));
        if let (Some((_, repo)), Ok(Some(root))) = (self.local(), host::info().map(|i| i.root)) {
            remember_local(&repo.id, &root);
        }
    }

    fn refresh_pages(&mut self) {
        let Some((site, repo)) = self.local() else {
            self.pulls.clear();
            self.issues.clear();
            self.runs.clear();
            return;
        };
        if !self.tabs_shown() {
            match pages::pulls(&site, &repo, false) {
                Ok(list) => self.pulls = list,
                Err(e) => self.notice = format!("Запросы на слияние: {e}"),
            }
            return;
        }
        let mut problems = Vec::new();
        match pages::pulls(&site, &repo, self.closed && self.tab == "pulls") {
            Ok(list) => self.pulls = list,
            Err(e) => problems.push(format!("запросы: {e}")),
        }
        match pages::issues(&site, &repo, self.closed && self.tab == "issues") {
            Ok(list) => self.issues = list,
            Err(e) => problems.push(format!("задачи: {e}")),
        }
        match pages::runs(&site, &repo) {
            Ok(list) => self.runs = list,
            Err(e) => problems.push(format!("сборки: {e}")),
        }
        if let Some(first) = problems.first() {
            self.notice = first.chars().take(300).collect();
        }
        self.load_detail();
    }

    fn load_detail(&mut self) {
        if self.tab != "pulls" {
            return;
        }
        let Some((site, repo)) = self.local() else {
            return;
        };
        let wanted = if self.card.is_empty() {
            self.pulls.first().map(|p| p.number)
        } else {
            self.card.parse().ok()
        };
        let Some(pull) = self.pulls.iter_mut().find(|p| Some(p.number) == wanted) else {
            return;
        };
        if pull.detail.is_empty() {
            pull.detail = pages::detail(&site, &repo, pull.number).unwrap_or_default();
        }
        if pull.checks.is_empty() && site.kind == Kind::GitHub && !pull.sha.is_empty() {
            pull.checks = pages::checks(&site, &repo, &pull.sha).unwrap_or_default();
        }
    }

    fn load_repos(&mut self) {
        self.notice.clear();
        self.working("Загружаю список репозиториев…");
        match forge::repos(&self.site) {
            Ok((login, repos)) => {
                let mut list = accounts();
                if let Some(account) = list
                    .iter_mut()
                    .find(|a| a.slot == self.site.secret && a.login != login)
                {
                    account.login = login.clone();
                    save_accounts(&list);
                }
                self.account = login;
                self.repos = repos;
                self.loaded = true;
            }
            Err(e) => self.notice = format!("Список репозиториев: {e}"),
        }
        self.busy.clear();
    }

    fn start(&mut self) {
        if self.git_version.is_empty() {
            self.git_version = git(&["version"])
                .map(|v| v.trim().trim_start_matches("git version ").to_owned())
                .unwrap_or_default();
        }
        let account = active_account();
        let site = account
            .as_ref()
            .map(Account::site)
            .unwrap_or_else(|| site_of(self.choice).with_secret(""));
        if site.secret != self.site.secret {
            self.repos.clear();
            self.loaded = false;
            self.account = account.map(|a| a.login).unwrap_or_default();
        }
        self.choice = site.kind;
        self.site = site;
        self.refresh_local();
        self.screen = if self.problem.is_none() {
            Screen::Repo
        } else if self.site.stored() {
            Screen::Repos
        } else {
            Screen::Connect
        };
        if self.tab.is_empty() {
            self.tab = "changes".into();
        }
    }

    fn enter(&mut self) {
        match self.screen {
            Screen::Repos if !self.loaded => self.load_repos(),
            Screen::Repo => self.refresh_pages(),
            _ => {}
        }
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

    fn connect_spec(&self) -> Value {
        let kind = self.choice;
        let site = site_of(kind);
        let (help, hint) = match kind {
            Kind::GitHub => (
                vec![
                    json!({"text": "1. Откройте ", "link": "создание токена на GitHub", "url": "https://github.com/settings/personal-access-tokens/new", "after": "."}),
                    json!({"text": "2. Срок — по желанию, доступ — «All repositories» или выбранные."}),
                    json!({"text": "3. Права:"}),
                    json!({"rights": [
                        ["Contents", "чтение и запись", true],
                        ["Pull requests", "чтение и запись", true],
                        ["Issues", "чтение и запись", true],
                        ["Actions", "чтение", false],
                        ["Metadata", "чтение", false],
                    ]}),
                    json!({"text": "4. Скопируйте токен и вставьте выше."}),
                ],
                "github_pat_…",
            ),
            Kind::GitLab => (
                vec![
                    json!({"text": "1. Откройте ", "link": "токены доступа GitLab", "url": format!("{}/-/user_settings/personal_access_tokens", site.web), "after": "."}),
                    json!({"text": "2. Срок — по желанию. Отметьте права:"}),
                    json!({"rights": [
                        ["api", "чтение и запись", true],
                        ["write_repository", "отправка коммитов", true],
                    ]}),
                    json!({"text": "3. Скопируйте токен и вставьте выше."}),
                ],
                "glpat-…",
            ),
        };
        let mut spec = json!({
            "type": "connect",
            "title": "Подключите GitHub или GitLab",
            "forges": ["GitHub", "GitLab"],
            "forge": if kind == Kind::GitLab { 1 } else { 0 },
            "secret": new_slot(kind),
            "back": self.site.stored(),
            "saved_title": "Сохранённые подключения",
            "new_title": "Или новый токен",
            "saved_button": "Подключить",
            "remove_hint": "Удалить сохранённый токен",
            "saved": accounts()
                .iter()
                .filter(|a| stored(&a.slot))
                .map(|a| json!({
                    "id": a.slot,
                    "label": if a.login.is_empty() { a.place() } else { a.login.clone() },
                    "note": a.place(),
                }))
                .collect::<Vec<_>>(),
            "back_hint": "К списку репозиториев",
            "label": "Токен доступа",
            "hint": hint,
            "button": "Подключить",
            "help_title": "Где взять токен",
            "help": help,
            "local_title": "Уже есть копия репозитория на диске?",
            "local_button": "Открыть папку с репозиторием",
            "footer": if self.git_version.is_empty() {
                "Git на компьютере не найден: без него можно править файлы прямо на сайте, а для копий на диске установите Git.".to_owned()
            } else {
                format!("Git на компьютере: найден, версия {}", self.git_version)
            },
            "busy": self.busy,
            "notice": self.notice,
        });
        if kind == Kind::GitLab {
            spec["address"] = json!({"label": "Адрес GitLab", "value": site.web});
        }
        spec
    }

    fn repos_spec(&self) -> Value {
        let local = local_paths();
        let mine = |r: &Repo| r.owner.eq_ignore_ascii_case(&self.account);
        let shown: Vec<&Repo> = self
            .repos
            .iter()
            .filter(|r| match self.filter {
                1 => mine(r),
                2 => !mine(r),
                3 => local.contains_key(&r.id),
                _ => true,
            })
            .collect();
        let on_disk = self
            .repos
            .iter()
            .filter(|r| local.contains_key(&r.id))
            .count();
        let items: Vec<Value> = shown
            .iter()
            .map(|r| {
                let mut parts = Vec::new();
                if let Some(n) = r.pulls {
                    parts.push(format!("Запросов: {n}"));
                }
                if let Some(n) = r.issues.filter(|n| *n > 0) {
                    parts.push(format!("Задач: {n}"));
                }
                match r.build.as_str() {
                    "ok" => parts.push("сборка прошла".into()),
                    "fail" => parts.push("сборка не прошла".into()),
                    "pending" => parts.push("сборка идёт".into()),
                    _ => {}
                }
                if !r.updated.is_empty() {
                    parts.push(r.updated.clone());
                }
                json!({
                    "id": r.id,
                    "name": if mine(r) { r.name.clone() } else { r.id.clone() },
                    "private": r.private,
                    "language": r.language,
                    "tag": if local.contains_key(&r.id) { "на диске" } else { "" },
                    "line": parts.join(" · "),
                    "state": r.build,
                    "description": r.description,
                })
            })
            .collect();
        let dir = host::setting::<String>("repos_dir")
            .ok()
            .filter(|d| !d.trim().is_empty())
            .or_else(|| {
                call("clone_dir", json!({}))
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
            })
            .unwrap_or_default();
        let name = self.site.kind.name();
        let current = accounts()
            .into_iter()
            .find(|a| a.slot == self.site.secret)
            .map(|a| a.title())
            .unwrap_or_else(|| name.to_owned());
        let mut menu: Vec<Value> = accounts()
            .into_iter()
            .filter(|a| a.slot != self.site.secret && stored(&a.slot))
            .map(|a| json!({"id": format!("use:{}", a.slot), "label": format!("Переключиться: {}", a.title())}))
            .collect();
        menu.push(json!({"id": "connect", "label": "Подключить ещё один токен…"}));
        menu.push(json!({"id": "logout", "label": "Отключиться", "separator": true}));
        menu.push(
            json!({"id": "remove", "label": format!("Удалить токен {current}…"), "danger": true}),
        );
        json!({
            "type": "repos",
            "account": if self.account.is_empty() { name.to_owned() } else { format!("{} · {name}", self.account) },
            "filters": [
                format!("Все · {}", self.repos.len()),
                "Мои",
                "Организации",
                format!("На диске · {on_disk}"),
            ],
            "filter": self.filter,
            "search_hint": "Найти репозиторий",
            "items": items,
            "selected": self.selected,
            "open_label": "Открыть",
            "remote_label": format!("Править на {name}"),
            "empty": if self.loaded { "Репозиториев не найдено" } else { "" },
            "buttons": [
                {"id": "clone_url", "label": "Клонировать по адресу…"},
                {"id": "new_repo", "label": format!("Новый репозиторий на {name}…")},
            ],
            "foot": format!("«Открыть» скачивает копию в {dir} при первом открытии. Папку можно сменить в настройках плагина."),
            "menu": menu,
            "busy": self.busy,
            "notice": self.notice,
        })
    }

    fn remote_spec(&self) -> Value {
        let Some(edit) = &self.edit else {
            return json!({"type": "remote"});
        };
        let name = edit.site.kind.name();
        let count = edit.queue.len();
        json!({
            "type": "remote",
            "repo": edit.repo.id,
            "tag": format!("на {name}"),
            "branch": edit.branch,
            "branches": edit.branches,
            "back_hint": "К списку репозиториев",
            "files": edit.files,
            "changed_label": "изменён",
            "empty": "Файлов нет",
            "queue": edit.queue.keys().map(|p| json!({"path": p, "code": "M"})).collect::<Vec<_>>(),
            "queue_title": format!("Не отправлено на {name} · {count} {}", files_word(count)),
            "message_hint": "Сообщение коммита",
            "targets": [format!("В ветку {}", edit.branch), "Новая ветка и запрос на слияние".to_owned()],
            "target": 1,
            "commit_label": format!("Зафиксировать на {name}"),
            "discard_label": "Отменить правки",
            "sent": edit.sent,
            "busy": self.busy,
            "notice": self.notice,
        })
    }

    fn page_spec(&self) -> Value {
        let name = self.local().map(|(s, _)| s.kind.name()).unwrap_or("GitHub");
        let filters = json!(["Открытые", "Закрытые"]);
        let open_id = |first: Option<String>| {
            if self.card.is_empty() {
                first.unwrap_or_default()
            } else {
                self.card.clone()
            }
        };
        match self.tab.as_str() {
            "pulls" => {
                let open = open_id(self.pulls.first().map(|p| p.number.to_string()));
                let cards: Vec<Value> = self
                    .pulls
                    .iter()
                    .map(|p| {
                        let id = p.number.to_string();
                        let mut buttons = Vec::new();
                        if !self.closed {
                            buttons.push(json!({"id": "merge", "label": "Слить", "primary": true}));
                        }
                        buttons.push(json!({"id": "diff", "label": "Изменения"}));
                        buttons.push(json!({"id": "web", "label": "Комментарии"}));
                        if !self.closed && p.branch != self.status.branch {
                            buttons.push(json!({"id": "checkout", "label": "Переключиться"}));
                        }
                        let checks: Vec<Value> = p
                            .checks
                            .iter()
                            .map(|(n, s)| {
                                let state = forge::rollup(s);
                                let word = match state {
                                    "ok" => "прошла",
                                    "fail" => "не прошла",
                                    _ => "идёт",
                                };
                                json!({"state": state, "text": format!("{n} — {word}")})
                            })
                            .collect();
                        let meta = if p.detail.is_empty() {
                            if p.draft {
                                "черновик".to_owned()
                            } else {
                                p.branch.clone()
                            }
                        } else {
                            p.detail.clone()
                        };
                        json!({
                            "id": id,
                            "number": format!("#{}", p.number),
                            "title": p.title,
                            "line": format!("{} → {}", p.branch, p.base),
                            "checks": checks,
                            "meta": meta,
                            "state": p.state,
                            "note": p.date,
                            "open": id == open,
                            "buttons": buttons,
                        })
                    })
                    .collect();
                json!({
                    "filters": filters,
                    "filter": u8::from(self.closed),
                    "action": {"id": "new_pull", "label": "Новый запрос"},
                    "empty": if self.closed { "Закрытых запросов нет" } else { "Открытых запросов нет" },
                    "cards": cards,
                })
            }
            "issues" => {
                let open = open_id(None);
                let cards: Vec<Value> = self
                    .issues
                    .iter()
                    .map(|i| {
                        let toggle = if self.closed {
                            json!({"id": "reopen", "label": "Открыть снова"})
                        } else {
                            json!({"id": "close", "label": "Закрыть задачу"})
                        };
                        json!({
                            "id": i.id,
                            "number": i.number,
                            "title": i.title,
                            "meta": i.meta,
                            "state": i.state,
                            "note": i.date,
                            "body": i.body,
                            "open": i.id == open,
                            "buttons": [{"id": "web", "label": format!("Открыть на {name}")}, toggle],
                        })
                    })
                    .collect();
                json!({
                    "filters": filters,
                    "filter": u8::from(self.closed),
                    "action": {"id": "new_issue", "label": "Новая задача"},
                    "empty": if self.closed { "Закрытых задач нет" } else { "Открытых задач нет" },
                    "cards": cards,
                })
            }
            _ => {
                let open = open_id(None);
                let cards: Vec<Value> = self
                    .runs
                    .iter()
                    .map(|r| {
                        json!({
                            "id": r.id,
                            "number": r.number,
                            "title": r.title,
                            "meta": r.meta,
                            "state": r.state,
                            "note": r.date,
                            "open": r.id == open,
                            "buttons": [{"id": "web", "label": format!("Открыть на {name}")}],
                        })
                    })
                    .collect();
                json!({
                    "action": {"id": "refresh", "label": "Обновить", "primary": false},
                    "empty": "Сборок пока не было",
                    "cards": cards,
                })
            }
        }
    }

    fn scm_spec(&self) -> Value {
        if let Some(problem) = &self.problem {
            return json!({"type": "scm", "problem": problem, "problem_actions": [{"id": "refresh", "label": "Обновить"}]});
        }
        let files = |list: &[Change]| -> Vec<Value> {
            list.iter()
                .map(|c| json!({"path": c.path, "status": c.code.to_string()}))
                .collect()
        };
        let commit_label = if self.status.staged.is_empty() && !self.status.changed.is_empty() {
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
        let tabs = self.tabs_shown();
        if let (Some((site, _)), false) = (self.local(), tabs) {
            sections.push(json!({
                "id": "pulls",
                "title": format!("Запросы на слияние · {}", site.kind.name()),
                "count": self.pulls.len(),
                "empty": "Открытых запросов нет",
                "items": self.pulls.iter().map(|p| json!({
                    "id": p.number.to_string(),
                    "label": format!("#{} {}", p.number, p.title),
                    "note": p.branch,
                    "state": p.state,
                    "tip": "Нажмите, чтобы слить",
                })).collect::<Vec<_>>(),
                "actions": [{"id": "pulls_refresh", "label": "Обновить"}, {"id": "new_pull", "label": "Создать…"}],
            }));
        }
        let mut spec = json!({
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
        });
        let any_token = any_token();
        if !self.site.stored()
            && let Some(menu) = spec["menu"].as_array_mut()
        {
            menu.push(json!({"id": "connect", "label": "Подключить GitHub или GitLab по токену…"}));
        }
        if let Some((site, repo)) = self.local() {
            spec["repo"] = json!({
                "name": repo.id,
                "note": site.kind.name(),
                "back": any_token,
                "back_hint": "К списку репозиториев",
                "web_hint": format!("Открыть на {}", site.kind.name()),
            });
        } else if any_token {
            spec["repo"] = json!({"name": "", "back": true, "back_hint": "К списку репозиториев"});
        }
        if tabs {
            let changes = self.status.staged.len() + self.status.changed.len();
            spec["tabs"] = json!([
                {"id": "changes", "label": "Изменения", "count": changes},
                {"id": "pulls", "label": "Запросы", "count": if self.closed && self.tab == "pulls" { 0 } else { self.pulls.len() }},
                {"id": "issues", "label": "Задачи", "count": if self.closed && self.tab == "issues" { 0 } else { self.issues.len() }},
                {"id": "runs", "label": "Сборки", "dot": self.runs.first().map(|r| r.state.clone()).unwrap_or_default()},
            ]);
            spec["tab"] = json!(self.tab);
            if self.tab != "changes" {
                spec["page"] = self.page_spec();
            }
        }
        spec
    }

    fn spec(&self) -> Value {
        match self.screen {
            Screen::Connect => self.connect_spec(),
            Screen::Repos => self.repos_spec(),
            Screen::Remote => self.remote_spec(),
            Screen::Repo => self.scm_spec(),
        }
    }

    fn show(&mut self) -> Result<(), String> {
        if self.api == 0 {
            self.api = call("api", json!({}))
                .ok()
                .and_then(|v| v.as_u64())
                .unwrap_or(1) as u32;
        }
        if self.api < 8 {
            return host::panel(
                "git",
                ui::column(vec![ui::text(
                    "Эта версия плагина Git работает в TrorPad 0.53 и новее. Обновите программу: Справка → Проверить обновления.",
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
        if self.screen == Screen::Repo {
            self.refresh_local();
            if self.problem.is_some() && any_token() {
                self.screen = if self.site.stored() {
                    Screen::Repos
                } else {
                    Screen::Connect
                };
            }
            let _ = self.gutter();
        }
        self.show()
    }

    fn run(&mut self, why: &str, args: &[&str]) -> Result<(), String> {
        host::because(why);
        let login = if matches!(args.first(), Some(&"push") | Some(&"pull") | Some(&"fetch")) {
            self.login()
        } else {
            None
        };
        git_login(args, login).map(|_| ())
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

    fn open_folder(&mut self, path: &str) -> Result<(), String> {
        call("open_folder", json!({"path": path})).map(|_| ())
    }

    fn clone_and_open(&mut self, url: &str, name: &str, id: Option<&str>) -> Result<(), String> {
        let login = id.map(|_| self.site.login()).or_else(|| {
            url.starts_with(&format!("{}/", self.site.web))
                .then(|| self.site.login())
                .filter(|_| self.site.stored())
        });
        let dir = host::setting::<String>("repos_dir").unwrap_or_default();
        self.working(&format!("Скачиваю {name}…"));
        host::because("скачать копию репозитория на этот компьютер");
        let mut params = json!({"url": url, "name": name, "dir": dir});
        if let Some(login) = login.filter(|_| self.site.stored()) {
            params["login"] = login;
        }
        let made = call("git_clone", params)?;
        let path = made["path"].as_str().unwrap_or_default().to_owned();
        if let Some(id) = id {
            remember_local(id, &path);
        }
        self.busy.clear();
        self.open_folder(&path)
    }

    fn open_repo(&mut self, id: &str) -> Result<(), String> {
        let repo = self
            .repos
            .iter()
            .find(|r| r.id == id)
            .cloned()
            .ok_or("репозиторий не найден")?;
        if let Some(path) = local_paths().get(id).cloned() {
            match self.open_folder(&path) {
                Ok(()) => return Ok(()),
                Err(_) => forget_local(id),
            }
        }
        let url = repo.clone_url(&self.site);
        self.clone_and_open(&url, &repo.name, Some(id))
    }

    fn start_edit(&mut self, id: &str) -> Result<(), String> {
        let repo = self
            .repos
            .iter()
            .find(|r| r.id == id)
            .cloned()
            .ok_or("репозиторий не найден")?;
        if let Some(edit) = &self.edit
            && !edit.queue.is_empty()
            && edit.repo.id != repo.id
        {
            return Err(format!(
                "Сначала отправьте или отмените правки в {}",
                edit.repo.id
            ));
        }
        if self.edit.as_ref().is_some_and(|e| e.repo.id == repo.id) {
            self.screen = Screen::Remote;
            return Ok(());
        }
        let branch = if repo.branch.is_empty() {
            "main".to_owned()
        } else {
            repo.branch.clone()
        };
        self.edit = Some(Edit {
            site: self.site.clone(),
            repo,
            branch,
            ..Edit::default()
        });
        self.screen = Screen::Remote;
        self.load_files()
    }

    fn load_files(&mut self) -> Result<(), String> {
        self.working("Загружаю список файлов…");
        let Some(edit) = self.edit.as_mut() else {
            return Ok(());
        };
        if edit.branches.is_empty() {
            edit.branches = forge::branches(&edit.site, &edit.repo).unwrap_or_default();
        }
        let files = forge::files(&edit.site, &edit.repo, &edit.branch)?;
        edit.files = files.paths;
        edit.modes = files.modes;
        if files.truncated {
            self.notice = "Репозиторий очень большой: показана только часть файлов.".into();
        }
        Ok(())
    }

    fn open_remote_file(&mut self, path: &str) -> Result<(), String> {
        let Some(edit) = &self.edit else {
            return Ok(());
        };
        let uri = format!("{}{path}", edit.prefix());
        let name = path.rsplit('/').next().unwrap_or(path).to_owned();
        let label = format!("{} · {}", edit.site.kind.name(), edit.branch);
        let text = match edit.queue.get(path) {
            Some(text) => text.clone(),
            None => {
                let (site, repo, branch) =
                    (edit.site.clone(), edit.repo.clone(), edit.branch.clone());
                self.working(&format!("Открываю {name}…"));
                forge::read(&site, &repo, &branch, path)?
            }
        };
        call(
            "open_doc",
            json!({"uri": uri, "name": name, "label": label, "text": text}),
        )
        .map(|_| ())
    }

    fn send_edits(&mut self, message: &str, target: usize) -> Result<(), String> {
        let message = message.trim();
        if message.is_empty() {
            return Err("Напишите сообщение коммита".into());
        }
        let Some(edit) = &self.edit else {
            return Ok(());
        };
        if edit.queue.is_empty() {
            return Err("Нет правок для отправки".into());
        }
        let files: Vec<(String, String, String)> = edit
            .queue
            .iter()
            .map(|(path, text)| {
                let mode = edit
                    .modes
                    .get(path)
                    .cloned()
                    .unwrap_or_else(|| "100644".into());
                (path.clone(), mode, text.clone())
            })
            .collect();
        let (site, repo, base) = (edit.site.clone(), edit.repo.clone(), edit.branch.clone());
        self.working(&format!("Отправляю на {}…", site.kind.name()));
        let sent = forge::send(&site, &repo, &base, &files, message, target == 1)?;
        if let Some(edit) = self.edit.as_mut() {
            edit.queue.clear();
            edit.sent += 1;
        }
        self.notice = match sent.pull {
            Some((number, _)) => format!("Создан запрос #{number} из ветки {}", sent.branch),
            None => format!("Отправлено в ветку {}", sent.branch),
        };
        if let Some((_, url)) = sent.pull.filter(|(_, url)| !url.is_empty()) {
            let _ = call("open_url", json!({"url": url}));
        }
        Ok(())
    }

    fn connect_event(&mut self, id: &str, value: &Value) -> Result<(), String> {
        match id {
            "forge" => {
                self.choice = if value["index"].as_u64() == Some(1) {
                    Kind::GitLab
                } else {
                    Kind::GitHub
                };
                self.notice.clear();
                Ok(())
            }
            "address" => {
                let address = value["value"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                host::storage_set("gitlab_url", &address)
            }
            "connected" => {
                let slot = value["key"].as_str().unwrap_or_default().to_owned();
                if value["ok"] != true {
                    return Err(format!(
                        "Токен не сохранён: {}",
                        value["error"].as_str().unwrap_or_default()
                    ));
                }
                let site = site_of(self.choice).with_secret(&slot);
                self.working("Проверяю токен…");
                match site.whoami() {
                    Ok(login) => {
                        let mut list = accounts();
                        for other in list.iter_mut().filter(|a| {
                            a.slot != slot
                                && a.login.is_empty()
                                && a.kind == site.kind
                                && a.web == site.web
                        }) {
                            other.login = other.site().whoami().unwrap_or_default();
                        }
                        for old in list.iter().filter(|a| {
                            a.slot != slot
                                && a.kind == site.kind
                                && a.web == site.web
                                && a.login == login
                        }) {
                            let _ = call("secret_clear", json!({"key": old.slot}));
                        }
                        list.retain(|a| {
                            a.slot != slot
                                && !(a.kind == site.kind && a.web == site.web && a.login == login)
                        });
                        list.push(Account {
                            slot: slot.clone(),
                            kind: site.kind,
                            web: site.web.clone(),
                            login: login.clone(),
                        });
                        save_accounts(&list);
                        host::storage_set("active", &slot)?;
                        self.site = site;
                        self.account = login;
                        self.loaded = false;
                        self.screen = Screen::Repos;
                        self.load_repos();
                        Ok(())
                    }
                    Err(e) => {
                        let _ = call("secret_clear", json!({"key": slot}));
                        Err(format!("Токен не подошёл: {e}"))
                    }
                }
            }
            "back" => {
                self.screen = Screen::Repos;
                if !self.loaded {
                    self.load_repos();
                }
                Ok(())
            }
            "saved_connect" => {
                let slot = value["id"].as_str().unwrap_or_default();
                match accounts().into_iter().find(|a| a.slot == slot) {
                    Some(account) => self.use_account(&account),
                    None => Ok(()),
                }
            }
            "saved_remove" => self.ask_remove(value["id"].as_str().unwrap_or_default()),
            "open_folder" => self.open_folder(""),
            "link" => call("open_url", json!({"url": value["url"]})).map(|_| ()),
            _ => Ok(()),
        }
    }

    fn repos_event(&mut self, id: &str, value: &Value) -> Result<(), String> {
        let field = |k: &str| value[k].as_str().unwrap_or_default().to_owned();
        match id {
            "refresh" => {
                self.load_repos();
                Ok(())
            }
            "filter" => {
                self.filter = value["index"].as_u64().unwrap_or(0) as usize;
                Ok(())
            }
            "select" => {
                self.selected = field("id");
                Ok(())
            }
            "open" => self.open_repo(&field("id")),
            "remote" => self.start_edit(&field("id")),
            "button" => match field("id").as_str() {
                "clone_url" => host::prompt("clone_url", "Адрес репозитория (https://…)", ""),
                "new_repo" => host::prompt("new_repo", "Имя нового репозитория", ""),
                _ => Ok(()),
            },
            "menu" => match field("id").as_str() {
                "connect" => {
                    self.choice = self.site.kind;
                    self.screen = Screen::Connect;
                    Ok(())
                }
                "logout" => {
                    self.sign_out();
                    Ok(())
                }
                "remove" => self.ask_remove(&self.site.secret.clone()),
                id => match id.strip_prefix("use:") {
                    Some(slot) => match accounts().into_iter().find(|a| a.slot == slot) {
                        Some(account) => self.use_account(&account),
                        None => Ok(()),
                    },
                    None => Ok(()),
                },
            },
            _ => Ok(()),
        }
    }

    fn sign_out(&mut self) {
        let current = accounts()
            .into_iter()
            .find(|a| a.slot == self.site.secret)
            .map(|a| a.title())
            .unwrap_or_else(|| self.site.kind.name().to_owned());
        let _ = host::storage_set("active", &OFF);
        self.choice = self.site.kind;
        self.site = site_of(self.choice).with_secret("");
        self.repos.clear();
        self.loaded = false;
        self.account.clear();
        self.screen = Screen::Connect;
        self.notice =
            format!("Отключено от {current}. Токен сохранён — подключиться снова можно ниже.");
    }

    fn ask_remove(&mut self, slot: &str) -> Result<(), String> {
        let Some(account) = accounts().into_iter().find(|a| a.slot == slot) else {
            return Ok(());
        };
        self.pending_remove = Some(account.slot.clone());
        host::pick(
            "remove_token",
            &format!(
                "Удалить сохранённый токен {}? Чтобы подключиться снова, его придётся вставить заново.",
                account.title()
            ),
            &["Удалить токен", "Отмена"],
        )
    }

    fn remove_token(&mut self, slot: &str) -> Result<(), String> {
        host::because("удалить токен из хранилища паролей");
        call("secret_clear", json!({"key": slot}))?;
        let mut list = accounts();
        let gone = list
            .iter()
            .find(|a| a.slot == slot)
            .map(Account::title)
            .unwrap_or_default();
        list.retain(|a| a.slot != slot);
        save_accounts(&list);
        if self.site.secret == slot {
            self.sign_out();
        }
        self.notice = format!("Токен {gone} удалён");
        Ok(())
    }

    fn use_account(&mut self, account: &Account) -> Result<(), String> {
        host::storage_set("active", &account.slot)?;
        if account.login.is_empty()
            && let Ok(login) = account.site().whoami()
        {
            let mut list = accounts();
            if let Some(found) = list.iter_mut().find(|a| a.slot == account.slot) {
                found.login = login;
                save_accounts(&list);
            }
        }
        let account = &accounts()
            .into_iter()
            .find(|a| a.slot == account.slot)
            .unwrap_or_else(|| account.clone());
        self.site = account.site();
        self.choice = account.kind;
        self.account = account.login.clone();
        self.repos.clear();
        self.loaded = false;
        self.filter = 0;
        self.selected.clear();
        self.screen = Screen::Repos;
        self.load_repos();
        Ok(())
    }

    fn remote_event(&mut self, id: &str, value: &Value) -> Result<(), String> {
        let field = |k: &str| value[k].as_str().unwrap_or_default().to_owned();
        match id {
            "back" => {
                self.screen = Screen::Repos;
                if !self.loaded {
                    self.load_repos();
                }
                Ok(())
            }
            "refresh" => self.load_files(),
            "branch" => {
                if self.edit.as_ref().is_some_and(|e| !e.queue.is_empty()) {
                    return Err("Сначала отправьте или отмените правки".into());
                }
                if let Some(edit) = self.edit.as_mut() {
                    edit.branch = field("name");
                }
                self.load_files()
            }
            "open" => self.open_remote_file(&field("path")),
            "commit" => {
                let target = value["target"].as_u64().unwrap_or(1) as usize;
                self.send_edits(&field("message"), target)
            }
            "discard" => {
                if let Some(edit) = self.edit.as_mut() {
                    edit.queue.clear();
                }
                self.notice =
                    "Правки отменены. Открытые вкладки остались — закройте их без сохранения."
                        .into();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn page_event(&mut self, id: &str, value: &Value) -> Option<Result<(), String>> {
        let field = |k: &str| value[k].as_str().unwrap_or_default().to_owned();
        let (site, repo) = self.local()?;
        Some(match id {
            "tab" => {
                self.tab = field("id");
                self.card.clear();
                if self.closed {
                    self.closed = false;
                    self.refresh_pages();
                } else {
                    self.load_detail();
                }
                Ok(())
            }
            "page_filter" => {
                self.closed = value["index"].as_u64() == Some(1);
                self.card.clear();
                self.working("refresh");
                self.refresh_pages();
                Ok(())
            }
            "page_action" => match field("id").as_str() {
                "new_pull" => {
                    return Some(host::prompt(
                        "new_pull",
                        "Заголовок запроса на слияние",
                        &self.log.first().map(|l| l.1.clone()).unwrap_or_default(),
                    ));
                }
                "new_issue" => return Some(host::prompt("new_issue", "Заголовок задачи", "")),
                _ => {
                    self.working("refresh");
                    self.refresh_pages();
                    Ok(())
                }
            },
            "card" => {
                self.card = field("id");
                self.load_detail();
                Ok(())
            }
            "card_button" => {
                let card = field("card");
                match (self.tab.as_str(), field("id").as_str()) {
                    ("pulls", "merge") => {
                        let Some(index) =
                            self.pulls.iter().position(|p| p.number.to_string() == card)
                        else {
                            return Some(Ok(()));
                        };
                        let pull = &self.pulls[index];
                        let title = format!(
                            "Слить #{} «{}» ({} → {})?",
                            pull.number, pull.title, pull.branch, pull.base
                        );
                        self.pending_merge = Some(index);
                        return Some(host::pick("merge", &title, &["Слить", "Отмена"]));
                    }
                    ("pulls", "diff") => {
                        let number: u64 = card.parse().unwrap_or(0);
                        return Some(
                            pages::diff(&site, &repo, number)
                                .and_then(|text| host::open_tab(&format!("#{number}.diff"), &text)),
                        );
                    }
                    ("pulls", "checkout") => {
                        let Some(pull) = self
                            .pulls
                            .iter()
                            .find(|p| p.number.to_string() == card)
                            .cloned()
                        else {
                            return Some(Ok(()));
                        };
                        let local = self.branches.contains(&pull.branch);
                        self.working("pull");
                        let fetched = if local {
                            Ok(())
                        } else {
                            self.run(
                                "получить ветку запроса с сервера",
                                &["fetch", "origin", &pull.branch],
                            )
                        };
                        fetched.and_then(|()| {
                            self.run("переключиться на ветку запроса", &["switch", &pull.branch])
                        })
                    }
                    ("pulls", "web") => {
                        let url = self
                            .pulls
                            .iter()
                            .find(|p| p.number.to_string() == card)
                            .map(|p| p.url.clone());
                        call("open_url", json!({"url": url})).map(|_| ())
                    }
                    ("issues", "close") | ("issues", "reopen") => {
                        let close = field("id") == "close";
                        pages::set_issue(&site, &repo, &card, close).map(|()| {
                            self.notice = if close {
                                format!("Задача #{card} закрыта")
                            } else {
                                format!("Задача #{card} открыта снова")
                            };
                            self.refresh_pages();
                        })
                    }
                    (_, "web") => {
                        let list = if self.tab == "issues" {
                            &self.issues
                        } else {
                            &self.runs
                        };
                        let url = list.iter().find(|i| i.id == card).map(|i| i.url.clone());
                        call("open_url", json!({"url": url})).map(|_| ())
                    }
                    _ => Ok(()),
                }
            }
            "web" => call("open_url", json!({"url": pages::web(&site, &repo)})).map(|_| ()),
            _ => return None,
        })
    }

    fn scm_event(&mut self, id: &str, value: &Value) -> Result<(), String> {
        let field = |k: &str| value[k].as_str().unwrap_or_default().to_owned();
        let path = field("path");
        let staged = value["staged"].as_bool().unwrap_or(false);
        if let Some(result) = self.page_event(id, value) {
            return result;
        }
        match id {
            "back" => {
                if !self.site.stored() {
                    self.screen = Screen::Connect;
                    return Ok(());
                }
                self.screen = Screen::Repos;
                if !self.loaded {
                    self.load_repos();
                }
                Ok(())
            }
            "refresh" => {
                self.working("refresh");
                self.refresh_local();
                self.refresh_pages();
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
            "new_branch" => host::prompt("new_branch", "Новая ветка", ""),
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
                "new_branch" => host::prompt("new_branch", "Новая ветка", ""),
                "connect" => {
                    self.choice = self.local().map_or(Kind::GitHub, |(site, _)| site.kind);
                    self.screen = Screen::Connect;
                    Ok(())
                }
                _ => Ok(()),
            },
            "commit" => self.commit(&field("message"), &field("action")),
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
            "open" => call("open_file", json!({"path": path})).map(|_| ()),
            "diff" => self.diff(&path, staged),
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
                host::pick("merge", &title, &["Слить", "Отмена"])
            }
            "section_action" => match field("id").as_str() {
                "pulls_refresh" => {
                    self.refresh_pages();
                    Ok(())
                }
                "new_pull" => host::prompt(
                    "new_pull",
                    "Заголовок запроса на слияние",
                    &self.log.first().map(|l| l.1.clone()).unwrap_or_default(),
                ),
                _ => Ok(()),
            },
            _ => Ok(()),
        }
    }
}

impl Plugin for Panel {
    fn command(&mut self, _id: &str) -> Result<(), String> {
        host::show_panel("git")?;
        self.open = true;
        if self.screen == Screen::Connect || self.screen == Screen::Repo {
            self.start();
        }
        let _ = self.show();
        self.enter();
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
            "folder" => {
                self.notice.clear();
                self.tab = "changes".into();
                self.closed = false;
                self.card.clear();
                self.refresh_local();
                if self.problem.is_none() {
                    self.screen = Screen::Repo;
                    let _ = self.show();
                    self.refresh_pages();
                } else {
                    self.notice = "В этой папке нет репозитория Git.".into();
                }
                let _ = self.gutter();
                return self.show();
            }
            "doc_saved" => {
                let uri = params["uri"].as_str().unwrap_or_default();
                let text = params["text"].as_str().unwrap_or_default();
                if let Some(edit) = self.edit.as_mut()
                    && let Some(path) = uri.strip_prefix(&edit.prefix())
                {
                    edit.queue.insert(path.to_owned(), text.to_owned());
                    self.notice.clear();
                    if self.open && self.screen == Screen::Remote {
                        return self.show();
                    }
                    return Ok(());
                }
                return Err("эта вкладка относится к другому репозиторию или ветке; откройте его в панели Git и сохраните снова".into());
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
                )
                .map(|_| ());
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
        if self.open && name == "saved" && self.screen == Screen::Repo {
            self.refresh_local();
            return self.show();
        }
        Ok(())
    }

    fn panel_open(&mut self, _panel: &str) -> Result<(), String> {
        self.open = true;
        self.notice.clear();
        if self.screen != Screen::Remote {
            self.start();
        }
        let _ = self.show();
        self.enter();
        self.show()
    }

    fn panel_event(&mut self, _panel: &str, id: &str, value: &Value) -> Result<(), String> {
        self.notice.clear();
        let result = match self.screen {
            Screen::Connect => self.connect_event(id, value),
            Screen::Repos => self.repos_event(id, value),
            Screen::Remote => self.remote_event(id, value),
            Screen::Repo => self.scm_event(id, value),
        };
        self.act(result)
    }

    fn answer(&mut self, id: &str, answer: Answer) -> Result<(), String> {
        let value = answer.value.trim().to_owned();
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
            "new_branch" if !value.is_empty() => {
                self.run("создать ветку и перейти на неё", &["switch", "-c", &value])
            }
            "merge" if answer.index == Some(0) => match (self.pending_merge.take(), self.local()) {
                (Some(i), Some((site, repo))) => match self.pulls.get(i).cloned() {
                    Some(pull) => pages::merge(&site, &repo, &pull).map(|()| {
                        self.notice = format!("Запрос #{} слит", pull.number);
                        self.card.clear();
                        self.refresh_pages();
                    }),
                    None => Ok(()),
                },
                _ => Ok(()),
            },
            "new_pull" if !value.is_empty() => match self.local() {
                Some((site, repo)) => pages::create_pull(&site, &repo, &value, &self.status.branch)
                    .map(|number| {
                        self.notice = format!("Создан запрос #{number}");
                        self.tab = if self.tabs_shown() {
                            "pulls".into()
                        } else {
                            self.tab.clone()
                        };
                        self.closed = false;
                        self.card = number.to_string();
                        self.refresh_pages();
                    }),
                None => Err("нет репозитория GitHub или GitLab".into()),
            },
            "new_issue" if !value.is_empty() => match self.local() {
                Some((site, repo)) => pages::create_issue(&site, &repo, &value).map(|number| {
                    self.notice = format!("Создана задача #{number}");
                    self.closed = false;
                    self.card = number.to_string();
                    self.refresh_pages();
                }),
                None => Ok(()),
            },
            "clone_url" if !value.is_empty() => {
                let name = value
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .trim_end_matches(".git")
                    .to_owned();
                self.clone_and_open(&value, &name, None)
            }
            "remove_token" => match (answer.index, self.pending_remove.take()) {
                (Some(0), Some(slot)) => self.remove_token(&slot),
                _ => Ok(()),
            },
            "new_repo" if !value.is_empty() => {
                self.working("Создаю репозиторий…");
                pages::new_repo(&self.site, &value).map(|id| {
                    self.notice = format!("Создан репозиторий {id}");
                    self.load_repos();
                    self.selected = id;
                    self.filter = 0;
                })
            }
            _ => Ok(()),
        };
        self.act(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_survive_storage_and_have_readable_titles() {
        let account = Account {
            slot: "gitlab_token:2".into(),
            kind: Kind::GitLab,
            web: "https://gitlab.firma.ru".into(),
            login: "jozef".into(),
        };
        assert_eq!(
            Account::from_value(&account.to_value()),
            Some(account.clone())
        );
        assert_eq!(account.title(), "jozef · gitlab.firma.ru");
        assert_eq!(account.site().secret, "gitlab_token:2");
        assert_eq!(account.site().api(), "https://gitlab.firma.ru/api/v4");
        let github = Account {
            slot: "github_token".into(),
            kind: Kind::GitHub,
            web: "https://github.com".into(),
            login: String::new(),
        };
        assert_eq!(github.title(), "GitHub");
        assert_eq!(Account::from_value(&json!({"kind": "GitHub"})), None);
    }
}
