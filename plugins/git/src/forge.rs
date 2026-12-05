use trorpad_plugin::{Value, host, json};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Kind {
    #[default]
    GitHub,
    GitLab,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::GitHub => "GitHub",
            Kind::GitLab => "GitLab",
        }
    }

    pub fn secret(self) -> &'static str {
        match self {
            Kind::GitHub => "github_token",
            Kind::GitLab => "gitlab_token",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Site {
    pub kind: Kind,
    pub web: String,
    pub secret: String,
}

impl Site {
    pub fn github() -> Self {
        Self {
            kind: Kind::GitHub,
            web: "https://github.com".into(),
            secret: Kind::GitHub.secret().into(),
        }
    }

    pub fn gitlab(address: &str) -> Self {
        let address = address.trim().trim_end_matches('/');
        let web = if address.is_empty() {
            "https://gitlab.com".to_owned()
        } else if address.contains("://") {
            address.to_owned()
        } else {
            format!("https://{address}")
        };
        Self {
            kind: Kind::GitLab,
            web,
            secret: Kind::GitLab.secret().into(),
        }
    }

    pub fn api(&self) -> String {
        match self.kind {
            Kind::GitHub => "https://api.github.com".into(),
            Kind::GitLab => format!("{}/api/v4", self.web),
        }
    }

    pub fn login(&self) -> Value {
        let user = match self.kind {
            Kind::GitHub => "x-access-token",
            Kind::GitLab => "oauth2",
        };
        json!({"url": self.web, "user": user, "secret": self.secret})
    }

    pub fn with_secret(mut self, slot: &str) -> Self {
        self.secret = slot.to_owned();
        self
    }

    pub fn stored(&self) -> bool {
        host::setting::<bool>(&self.secret).unwrap_or(false)
    }

    pub fn call(
        &self,
        method: &str,
        url: &str,
        body: Option<&Value>,
        accept: &str,
    ) -> Result<String, String> {
        let (auth_name, auth_value) = match self.kind {
            Kind::GitHub => (
                "Authorization",
                format!("Bearer {{secret:{}}}", self.secret),
            ),
            Kind::GitLab => ("PRIVATE-TOKEN", format!("{{secret:{}}}", self.secret)),
        };
        let mut headers = vec![("Accept", accept), ("Content-Type", "application/json")];
        if self.stored() {
            headers.push((auth_name, auth_value.as_str()));
        }
        if self.kind == Kind::GitHub {
            headers.push(("X-GitHub-Api-Version", "2022-11-28"));
        }
        let text = body.map(Value::to_string);
        let response = host::http_timeout(method, url, &headers, text.as_deref(), 90)?;
        if response.status >= 400 {
            let value: Value =
                trorpad_plugin::serde_json::from_str(&response.body).unwrap_or(Value::Null);
            let message = value
                .get("message")
                .or_else(|| value.get("error"))
                .map(|m| match m {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .unwrap_or_else(|| response.body.chars().take(200).collect());
            let hint = match response.status {
                401 => " — токен не подошёл или истёк",
                403 | 404 => " — у токена нет доступа к этому репозиторию или не хватает прав",
                _ => "",
            };
            return Err(format!("{} {message}{hint}", response.status));
        }
        Ok(response.body)
    }

    pub fn json(&self, method: &str, url: &str, body: Option<&Value>) -> Result<Value, String> {
        let accept = match self.kind {
            Kind::GitHub => "application/vnd.github+json",
            Kind::GitLab => "application/json",
        };
        let text = self.call(method, url, body, accept)?;
        Ok(trorpad_plugin::serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    pub fn whoami(&self) -> Result<String, String> {
        let user = self.json("GET", &format!("{}/user", self.api()), None)?;
        let key = match self.kind {
            Kind::GitHub => "login",
            Kind::GitLab => "username",
        };
        user[key]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "сервер не вернул имя пользователя".to_owned())
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Repo {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub private: bool,
    pub language: String,
    pub pulls: Option<u64>,
    pub issues: Option<u64>,
    pub build: String,
    pub updated: String,
    pub description: String,
    pub branch: String,
    pub web: String,
    pub project: String,
}

impl Repo {
    pub fn clone_url(&self, site: &Site) -> String {
        format!("{}/{}.git", site.web, self.id)
    }
}

pub fn date(iso: &str) -> String {
    let day = iso.get(..10).unwrap_or_default();
    let parts: Vec<&str> = day.split('-').collect();
    match parts.as_slice() {
        [y, m, d] => format!("{d}.{m}.{y}"),
        _ => String::new(),
    }
}

pub fn rollup(state: &str) -> &'static str {
    match state.to_ascii_lowercase().as_str() {
        "success" | "neutral" | "skipped" | "passed" | "completed" => "ok",
        "failure" | "error" | "failed" | "timed_out" | "cancelled" | "canceled"
        | "action_required" | "startup_failure" => "fail",
        "" => "",
        _ => "pending",
    }
}

const QUERY: &str = "query($after: String) { viewer { login repositories(first: 100, after: $after, orderBy: {field: PUSHED_AT, direction: DESC}, ownerAffiliations: [OWNER, COLLABORATOR, ORGANIZATION_MEMBER]) { pageInfo { hasNextPage endCursor } nodes { nameWithOwner name isPrivate description url pushedAt owner { login } primaryLanguage { name } defaultBranchRef { name target { ... on Commit { statusCheckRollup { state } } } } pullRequests(states: OPEN) { totalCount } issues(states: OPEN) { totalCount } } } } }";

pub fn github_repo(node: &Value) -> Repo {
    let s = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let id = s(&node["nameWithOwner"]);
    Repo {
        name: s(&node["name"]),
        owner: s(&node["owner"]["login"]),
        private: node["isPrivate"].as_bool().unwrap_or(false),
        language: s(&node["primaryLanguage"]["name"]),
        pulls: node["pullRequests"]["totalCount"].as_u64(),
        issues: node["issues"]["totalCount"].as_u64(),
        build: rollup(
            node["defaultBranchRef"]["target"]["statusCheckRollup"]["state"]
                .as_str()
                .unwrap_or_default(),
        )
        .to_owned(),
        updated: date(node["pushedAt"].as_str().unwrap_or_default()),
        description: s(&node["description"]),
        branch: s(&node["defaultBranchRef"]["name"]),
        web: s(&node["url"]),
        project: id.clone(),
        id,
    }
}

pub fn gitlab_repo(node: &Value) -> Repo {
    let s = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let id = s(&node["path_with_namespace"]);
    Repo {
        name: s(&node["path"]),
        owner: s(&node["namespace"]["full_path"]),
        private: s(&node["visibility"]) != "public",
        language: String::new(),
        pulls: None,
        issues: node["open_issues_count"].as_u64(),
        build: String::new(),
        updated: date(node["last_activity_at"].as_str().unwrap_or_default()),
        description: s(&node["description"]),
        branch: s(&node["default_branch"]),
        web: s(&node["web_url"]),
        project: id.replace('/', "%2F"),
        id,
    }
}

fn graphql_repos(site: &Site) -> Result<(String, Vec<Repo>), String> {
    let mut out = Vec::new();
    let mut login = String::new();
    let mut after = Value::Null;
    for _ in 0..5 {
        let reply = site.json(
            "POST",
            &format!("{}/graphql", site.api()),
            Some(&json!({"query": QUERY, "variables": {"after": after}})),
        )?;
        if reply["data"].is_null() {
            let message = reply["errors"][0]["message"]
                .as_str()
                .unwrap_or("не удалось получить список репозиториев");
            return Err(message.to_owned());
        }
        let viewer = &reply["data"]["viewer"];
        login = viewer["login"].as_str().unwrap_or_default().to_owned();
        let list = &viewer["repositories"];
        out.extend(
            list["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .map(github_repo),
        );
        if !list["pageInfo"]["hasNextPage"].as_bool().unwrap_or(false) {
            break;
        }
        after = list["pageInfo"]["endCursor"].clone();
    }
    Ok((login, out))
}

fn rest_repos(site: &Site) -> Result<(String, Vec<Repo>), String> {
    let login = site.whoami()?;
    let mut out = Vec::new();
    for page in 1..=5 {
        let list = site.json(
            "GET",
            &format!(
                "{}/user/repos?per_page=100&sort=pushed&page={page}&affiliation=owner,collaborator,organization_member",
                site.api()
            ),
            None,
        )?;
        let items = list.as_array().cloned().unwrap_or_default();
        for item in &items {
            let s = |v: &Value| v.as_str().unwrap_or_default().to_owned();
            let id = s(&item["full_name"]);
            out.push(Repo {
                name: s(&item["name"]),
                owner: s(&item["owner"]["login"]),
                private: item["private"].as_bool().unwrap_or(false),
                language: s(&item["language"]),
                pulls: None,
                issues: None,
                build: String::new(),
                updated: date(item["pushed_at"].as_str().unwrap_or_default()),
                description: s(&item["description"]),
                branch: s(&item["default_branch"]),
                web: s(&item["html_url"]),
                project: id.clone(),
                id,
            });
        }
        if items.len() < 100 {
            break;
        }
    }
    Ok((login, out))
}

pub fn repos(site: &Site) -> Result<(String, Vec<Repo>), String> {
    match site.kind {
        Kind::GitHub => graphql_repos(site).or_else(|_| rest_repos(site)),
        Kind::GitLab => {
            let login = site.whoami()?;
            let mut out = Vec::new();
            for page in 1..=5 {
                let list = site.json(
                    "GET",
                    &format!(
                        "{}/projects?membership=true&order_by=last_activity_at&per_page=100&page={page}",
                        site.api()
                    ),
                    None,
                )?;
                let items = list.as_array().cloned().unwrap_or_default();
                let full = items.len() == 100;
                out.extend(items.iter().map(gitlab_repo));
                if !full {
                    break;
                }
            }
            Ok((login, out))
        }
    }
}

pub fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub fn encode_all(text: &str) -> String {
    encode(text).replace('/', "%2F")
}

pub fn sort_paths(paths: &mut [String]) {
    paths.sort_by_cached_key(|p| {
        let parts: Vec<&str> = p.split('/').collect();
        parts
            .iter()
            .enumerate()
            .map(|(i, part)| (u8::from(i + 1 == parts.len()), part.to_lowercase()))
            .collect::<Vec<_>>()
    });
}

pub struct Files {
    pub paths: Vec<String>,
    pub modes: std::collections::HashMap<String, String>,
    pub truncated: bool,
}

pub fn files(site: &Site, repo: &Repo, branch: &str) -> Result<Files, String> {
    let mut paths = Vec::new();
    let mut modes = std::collections::HashMap::new();
    let mut truncated = false;
    match site.kind {
        Kind::GitHub => {
            let tree = site.json(
                "GET",
                &format!(
                    "{}/repos/{}/git/trees/{}?recursive=1",
                    site.api(),
                    repo.id,
                    encode_all(branch)
                ),
                None,
            )?;
            truncated = tree["truncated"].as_bool().unwrap_or(false);
            for item in tree["tree"].as_array().into_iter().flatten() {
                if item["type"] == "blob" {
                    let path = item["path"].as_str().unwrap_or_default().to_owned();
                    modes.insert(
                        path.clone(),
                        item["mode"].as_str().unwrap_or("100644").to_owned(),
                    );
                    paths.push(path);
                }
            }
        }
        Kind::GitLab => {
            for page in 1..=20 {
                let list = site.json(
                    "GET",
                    &format!(
                        "{}/projects/{}/repository/tree?recursive=true&per_page=100&page={page}&ref={}",
                        site.api(),
                        repo.project,
                        encode_all(branch)
                    ),
                    None,
                )?;
                let items = list.as_array().cloned().unwrap_or_default();
                for item in &items {
                    if item["type"] == "blob" {
                        paths.push(item["path"].as_str().unwrap_or_default().to_owned());
                    }
                }
                if items.len() < 100 {
                    break;
                }
                truncated = page == 20;
            }
        }
    }
    sort_paths(&mut paths);
    Ok(Files {
        paths,
        modes,
        truncated,
    })
}

pub fn branches(site: &Site, repo: &Repo) -> Result<Vec<String>, String> {
    let url = match site.kind {
        Kind::GitHub => format!("{}/repos/{}/branches?per_page=100", site.api(), repo.id),
        Kind::GitLab => format!(
            "{}/projects/{}/repository/branches?per_page=100",
            site.api(),
            repo.project
        ),
    };
    let list = site.json("GET", &url, None)?;
    Ok(list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| b["name"].as_str().map(str::to_owned))
        .collect())
}

pub fn read(site: &Site, repo: &Repo, branch: &str, path: &str) -> Result<String, String> {
    let text = match site.kind {
        Kind::GitHub => site.call(
            "GET",
            &format!(
                "{}/repos/{}/contents/{}?ref={}",
                site.api(),
                repo.id,
                encode(path),
                encode_all(branch)
            ),
            None,
            "application/vnd.github.raw",
        )?,
        Kind::GitLab => site.call(
            "GET",
            &format!(
                "{}/projects/{}/repository/files/{}/raw?ref={}",
                site.api(),
                repo.project,
                encode_all(path),
                encode_all(branch)
            ),
            None,
            "*/*",
        )?,
    };
    if text.contains('\u{FFFD}') || text.contains('\0') {
        return Err("это не текстовый файл, его нельзя открыть в редакторе".into());
    }
    Ok(text)
}

pub fn slug(message: &str) -> String {
    let mut out = String::new();
    for ch in message.to_lowercase().chars() {
        let mapped = match ch {
            'a'..='z' | '0'..='9' => Some(ch.to_string()),
            'а' => Some("a".into()),
            'б' => Some("b".into()),
            'в' => Some("v".into()),
            'г' => Some("g".into()),
            'д' => Some("d".into()),
            'е' | 'ё' | 'э' => Some("e".into()),
            'ж' => Some("zh".into()),
            'з' => Some("z".into()),
            'и' | 'й' | 'ы' => Some("i".into()),
            'к' => Some("k".into()),
            'л' => Some("l".into()),
            'м' => Some("m".into()),
            'н' => Some("n".into()),
            'о' => Some("o".into()),
            'п' => Some("p".into()),
            'р' => Some("r".into()),
            'с' => Some("s".into()),
            'т' => Some("t".into()),
            'у' => Some("u".into()),
            'ф' => Some("f".into()),
            'х' => Some("h".into()),
            'ц' => Some("c".into()),
            'ч' => Some("ch".into()),
            'ш' | 'щ' => Some("sh".into()),
            'ю' => Some("yu".into()),
            'я' => Some("ya".into()),
            'ъ' | 'ь' => Some(String::new()),
            _ => None,
        };
        match mapped {
            Some(part) => out.push_str(&part),
            None if !out.ends_with('-') && !out.is_empty() => out.push('-'),
            None => {}
        }
        if out.len() >= 40 {
            break;
        }
    }
    let out = out.trim_matches('-').to_owned();
    if out.is_empty() { "edit".into() } else { out }
}

pub struct Sent {
    pub pull: Option<(u64, String)>,
    pub branch: String,
}

pub fn send(
    site: &Site,
    repo: &Repo,
    base: &str,
    files: &[(String, String, String)],
    message: &str,
    new_branch: bool,
) -> Result<Sent, String> {
    let api = site.api();
    let target = if new_branch {
        format!("trorpad/{}", slug(message))
    } else {
        base.to_owned()
    };
    match site.kind {
        Kind::GitHub => {
            let head = site.json(
                "GET",
                &format!("{api}/repos/{}/git/ref/heads/{}", repo.id, encode(base)),
                None,
            )?;
            let parent = head["object"]["sha"]
                .as_str()
                .ok_or("не удалось узнать последний коммит ветки")?
                .to_owned();
            let commit = site.json(
                "GET",
                &format!("{api}/repos/{}/git/commits/{parent}", repo.id),
                None,
            )?;
            let base_tree = commit["tree"]["sha"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let entries: Vec<Value> = files
                .iter()
                .map(|(path, mode, text)| {
                    json!({"path": path, "mode": mode, "type": "blob", "content": text})
                })
                .collect();
            let tree = site.json(
                "POST",
                &format!("{api}/repos/{}/git/trees", repo.id),
                Some(&json!({"base_tree": base_tree, "tree": entries})),
            )?;
            let made = site.json(
                "POST",
                &format!("{api}/repos/{}/git/commits", repo.id),
                Some(&json!({"message": message, "tree": tree["sha"], "parents": [parent]})),
            )?;
            let sha = made["sha"].as_str().unwrap_or_default().to_owned();
            let mut branch = target.clone();
            if new_branch {
                let mut attempt = 1;
                loop {
                    let result = site.json(
                        "POST",
                        &format!("{api}/repos/{}/git/refs", repo.id),
                        Some(&json!({"ref": format!("refs/heads/{branch}"), "sha": sha})),
                    );
                    match result {
                        Ok(_) => break,
                        Err(e) if e.starts_with("422") && attempt < 20 => {
                            attempt += 1;
                            branch = format!("{target}-{attempt}");
                        }
                        Err(e) => return Err(e),
                    }
                }
                let pull = site.json(
                    "POST",
                    &format!("{api}/repos/{}/pulls", repo.id),
                    Some(&json!({"title": message, "head": branch, "base": base})),
                )?;
                Ok(Sent {
                    pull: Some((
                        pull["number"].as_u64().unwrap_or(0),
                        pull["html_url"].as_str().unwrap_or_default().to_owned(),
                    )),
                    branch,
                })
            } else {
                site.json(
                    "PATCH",
                    &format!("{api}/repos/{}/git/refs/heads/{}", repo.id, encode(base)),
                    Some(&json!({"sha": sha})),
                )?;
                Ok(Sent { pull: None, branch })
            }
        }
        Kind::GitLab => {
            let actions: Vec<Value> = files
                .iter()
                .map(|(path, _, text)| json!({"action": "update", "file_path": path, "content": text}))
                .collect();
            let mut branch = target.clone();
            let mut attempt = 1;
            loop {
                let mut body =
                    json!({"branch": branch, "commit_message": message, "actions": actions});
                if new_branch {
                    body["start_branch"] = json!(base);
                }
                let result = site.json(
                    "POST",
                    &format!("{api}/projects/{}/repository/commits", repo.project),
                    Some(&body),
                );
                match result {
                    Ok(_) => break,
                    Err(e) if new_branch && e.starts_with("400") && attempt < 20 => {
                        attempt += 1;
                        branch = format!("{target}-{attempt}");
                    }
                    Err(e) => return Err(e),
                }
            }
            if !new_branch {
                return Ok(Sent { pull: None, branch });
            }
            let made = site.json(
                "POST",
                &format!("{api}/projects/{}/merge_requests", repo.project),
                Some(&json!({"title": message, "source_branch": branch, "target_branch": base})),
            )?;
            Ok(Sent {
                pull: Some((
                    made["iid"].as_u64().unwrap_or(0),
                    made["web_url"].as_str().unwrap_or_default().to_owned(),
                )),
                branch,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_graphql_nodes_become_repos() {
        let node = json!({
            "nameWithOwner": "Jozef2J/tror", "name": "tror", "isPrivate": false,
            "description": "Editor", "url": "https://github.com/Jozef2J/tror",
            "pushedAt": "2026-12-04T15:30:00Z", "owner": {"login": "Jozef2J"},
            "primaryLanguage": {"name": "Rust"},
            "defaultBranchRef": {"name": "main", "target": {"statusCheckRollup": {"state": "SUCCESS"}}},
            "pullRequests": {"totalCount": 1}, "issues": {"totalCount": 4}
        });
        let repo = github_repo(&node);
        assert_eq!(repo.id, "Jozef2J/tror");
        assert_eq!((repo.pulls, repo.issues), (Some(1), Some(4)));
        assert_eq!(repo.build, "ok");
        assert_eq!(repo.updated, "04.12.2026");
        assert_eq!(repo.branch, "main");
        assert_eq!(
            repo.clone_url(&Site::github()),
            "https://github.com/Jozef2J/tror.git"
        );
    }

    #[test]
    fn gitlab_projects_become_repos() {
        let node = json!({"path_with_namespace": "web/shop", "path": "shop", "visibility": "private",
            "namespace": {"full_path": "web"}, "open_issues_count": 3, "default_branch": "master",
            "last_activity_at": "2026-01-02T00:00:00Z", "web_url": "https://gitlab.firma.ru/web/shop"});
        let repo = gitlab_repo(&node);
        assert_eq!(repo.project, "web%2Fshop");
        assert!(repo.private);
        let site = Site::gitlab("gitlab.firma.ru/");
        assert_eq!(site.api(), "https://gitlab.firma.ru/api/v4");
        assert_eq!(
            repo.clone_url(&site),
            "https://gitlab.firma.ru/web/shop.git"
        );
    }

    #[test]
    fn paths_sort_folders_first_and_encode() {
        let mut paths: Vec<String> = [
            "README.md",
            "src/main.rs",
            "src/app/mod.rs",
            "Cargo.toml",
            "docs/index.html",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        sort_paths(&mut paths);
        assert_eq!(
            paths,
            [
                "docs/index.html",
                "src/app/mod.rs",
                "src/main.rs",
                "Cargo.toml",
                "README.md"
            ]
        );
        assert_eq!(
            encode("docs/Мой файл.md"),
            "docs/%D0%9C%D0%BE%D0%B9%20%D1%84%D0%B0%D0%B9%D0%BB.md"
        );
        assert_eq!(encode_all("a/b c"), "a%2Fb%20c");
    }

    #[test]
    fn branch_names_from_messages() {
        assert_eq!(
            slug("Обновил описание установки"),
            "obnovil-opisanie-ustanovki"
        );
        assert_eq!(slug("Fix: FTP links!"), "fix-ftp-links");
        assert_eq!(slug("!!!"), "edit");
        assert_eq!(rollup("SUCCESS"), "ok");
        assert_eq!(rollup("in_progress"), "pending");
        assert_eq!(rollup("failure"), "fail");
    }
}
