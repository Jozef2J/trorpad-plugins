use crate::forge::{Kind, Repo, Site, date, encode, rollup};
use trorpad_plugin::{Value, json};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pull {
    pub number: u64,
    pub title: String,
    pub branch: String,
    pub base: String,
    pub sha: String,
    pub state: String,
    pub checks: Vec<(String, String)>,
    pub date: String,
    pub url: String,
    pub draft: bool,
    pub dependabot: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Item {
    pub id: String,
    pub number: String,
    pub title: String,
    pub meta: String,
    pub state: String,
    pub date: String,
    pub body: String,
    pub url: String,
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

pub fn summary(states: &[&str]) -> String {
    if states.is_empty() {
        String::new()
    } else if states.iter().any(|s| rollup(s) == "fail") {
        "fail".into()
    } else if states.iter().all(|s| rollup(s) == "ok") {
        "ok".into()
    } else {
        "pending".into()
    }
}

pub fn pulls(site: &Site, repo: &Repo, closed: bool) -> Result<Vec<Pull>, String> {
    let api = site.api();
    let mut out = Vec::new();
    match site.kind {
        Kind::GitHub => {
            let state = if closed { "closed" } else { "open" };
            let list = site.json(
                "GET",
                &format!("{api}/repos/{}/pulls?state={state}&per_page=100", repo.id),
                None,
            )?;
            for (i, item) in list.as_array().into_iter().flatten().enumerate() {
                let mut pull = Pull {
                    dependabot: item["user"]["login"] == "dependabot[bot]",
                    number: item["number"].as_u64().unwrap_or(0),
                    title: s(&item["title"]),
                    branch: s(&item["head"]["ref"]),
                    base: s(&item["base"]["ref"]),
                    sha: s(&item["head"]["sha"]),
                    date: date(item["updated_at"].as_str().unwrap_or_default()),
                    url: s(&item["html_url"]),
                    draft: item["draft"].as_bool().unwrap_or(false),
                    ..Pull::default()
                };
                if closed {
                    pull.state = if item["merged_at"].is_null() {
                        "fail".into()
                    } else {
                        "accent".into()
                    };
                } else if i < 10 {
                    pull.checks = checks(site, repo, &pull.sha).unwrap_or_default();
                    let states: Vec<&str> = pull.checks.iter().map(|c| c.1.as_str()).collect();
                    pull.state = summary(&states);
                }
                out.push(pull);
            }
        }
        Kind::GitLab => {
            let state = if closed { "merged" } else { "opened" };
            let list = site.json(
                "GET",
                &format!(
                    "{api}/projects/{}/merge_requests?state={state}&per_page=30",
                    repo.project
                ),
                None,
            )?;
            for (i, item) in list.as_array().into_iter().flatten().enumerate() {
                let mut pull = Pull {
                    number: item["iid"].as_u64().unwrap_or(0),
                    title: s(&item["title"]),
                    branch: s(&item["source_branch"]),
                    base: s(&item["target_branch"]),
                    sha: s(&item["sha"]),
                    date: date(item["updated_at"].as_str().unwrap_or_default()),
                    url: s(&item["web_url"]),
                    draft: item["draft"].as_bool().unwrap_or(false),
                    ..Pull::default()
                };
                if closed {
                    pull.state = "accent".into();
                } else if i < 10 {
                    let full = site.json(
                        "GET",
                        &format!(
                            "{api}/projects/{}/merge_requests/{}",
                            repo.project, pull.number
                        ),
                        None,
                    );
                    if let Ok(full) = full {
                        let status = s(&full["head_pipeline"]["status"]);
                        if !status.is_empty() {
                            pull.checks = vec![("pipeline".into(), status.clone())];
                            pull.state = rollup(&status).to_owned();
                        }
                    }
                }
                out.push(pull);
            }
        }
    }
    Ok(out)
}

pub fn checks(site: &Site, repo: &Repo, sha: &str) -> Result<Vec<(String, String)>, String> {
    let runs = site.json(
        "GET",
        &format!(
            "{}/repos/{}/commits/{sha}/check-runs?per_page=30",
            site.api(),
            repo.id
        ),
        None,
    )?;
    Ok(runs["check_runs"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            let state = r["conclusion"]
                .as_str()
                .or_else(|| r["status"].as_str())
                .unwrap_or("pending")
                .to_owned();
            (s(&r["name"]), state)
        })
        .collect())
}

pub fn detail(site: &Site, repo: &Repo, number: u64) -> Result<String, String> {
    let api = site.api();
    match site.kind {
        Kind::GitHub => {
            let full = site.json(
                "GET",
                &format!("{api}/repos/{}/pulls/{number}", repo.id),
                None,
            )?;
            let comments = full["comments"].as_u64().unwrap_or(0)
                + full["review_comments"].as_u64().unwrap_or(0);
            Ok(format!(
                "Файлов: {} · +{} −{} · комментариев: {comments}",
                full["changed_files"].as_u64().unwrap_or(0),
                full["additions"].as_u64().unwrap_or(0),
                full["deletions"].as_u64().unwrap_or(0)
            ))
        }
        Kind::GitLab => {
            let full = site.json(
                "GET",
                &format!("{api}/projects/{}/merge_requests/{number}", repo.project),
                None,
            )?;
            Ok(format!(
                "Файлов: {} · комментариев: {}",
                s(&full["changes_count"]),
                full["user_notes_count"].as_u64().unwrap_or(0)
            ))
        }
    }
}

pub fn diff(site: &Site, repo: &Repo, number: u64) -> Result<String, String> {
    let api = site.api();
    match site.kind {
        Kind::GitHub => site.call(
            "GET",
            &format!("{api}/repos/{}/pulls/{number}", repo.id),
            None,
            "application/vnd.github.diff",
        ),
        Kind::GitLab => {
            let full = site.json(
                "GET",
                &format!(
                    "{api}/projects/{}/merge_requests/{number}/changes",
                    repo.project
                ),
                None,
            )?;
            let mut text = String::new();
            for change in full["changes"].as_array().into_iter().flatten() {
                text.push_str(&format!(
                    "diff --git a/{} b/{}\n--- a/{}\n+++ b/{}\n{}\n",
                    s(&change["old_path"]),
                    s(&change["new_path"]),
                    s(&change["old_path"]),
                    s(&change["new_path"]),
                    s(&change["diff"]).trim_end()
                ));
            }
            Ok(text)
        }
    }
}

pub fn merge(site: &Site, repo: &Repo, pull: &Pull) -> Result<(), String> {
    let api = site.api();
    match site.kind {
        Kind::GitHub => site.json(
            "PUT",
            &format!("{api}/repos/{}/pulls/{}/merge", repo.id, pull.number),
            Some(&json!({"sha": pull.sha})),
        ),
        Kind::GitLab => site.json(
            "PUT",
            &format!(
                "{api}/projects/{}/merge_requests/{}/merge",
                repo.project, pull.number
            ),
            Some(&json!({"sha":pull.sha})),
        ),
    }
    .and_then(|reply| if reply["merged"] == false {Err("Не удалось объединить запрос. Обновите его состояние.".into())} else {Ok(())})
}

pub fn create_pull(site: &Site, repo: &Repo, title: &str, head: &str) -> Result<u64, String> {
    let api = site.api();
    match site.kind {
        Kind::GitHub => {
            let info = site.json("GET", &format!("{api}/repos/{}", repo.id), None)?;
            let base = info["default_branch"].as_str().unwrap_or("main").to_owned();
            if base == head {
                return Err(format!(
                    "вы на основной ветке {base}: сначала создайте отдельную ветку"
                ));
            }
            let made = site.json(
                "POST",
                &format!("{api}/repos/{}/pulls", repo.id),
                Some(&json!({"title": title, "head": head, "base": base})),
            )?;
            Ok(made["number"].as_u64().unwrap_or(0))
        }
        Kind::GitLab => {
            let info = site.json("GET", &format!("{api}/projects/{}", repo.project), None)?;
            let base = info["default_branch"].as_str().unwrap_or("main").to_owned();
            if base == head {
                return Err(format!(
                    "вы на основной ветке {base}: сначала создайте отдельную ветку"
                ));
            }
            let made = site.json(
                "POST",
                &format!("{api}/projects/{}/merge_requests", repo.project),
                Some(&json!({"title": title, "source_branch": head, "target_branch": base})),
            )?;
            Ok(made["iid"].as_u64().unwrap_or(0))
        }
    }
}

pub fn issues(site: &Site, repo: &Repo, closed: bool) -> Result<Vec<Item>, String> {
    let api = site.api();
    let mut out = Vec::new();
    match site.kind {
        Kind::GitHub => {
            let state = if closed { "closed" } else { "open" };
            let list = site.json(
                "GET",
                &format!("{api}/repos/{}/issues?state={state}&per_page=30", repo.id),
                None,
            )?;
            for item in list.as_array().into_iter().flatten() {
                if !item["pull_request"].is_null() {
                    continue;
                }
                let labels: Vec<String> = item["labels"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|l| s(&l["name"]))
                    .collect();
                out.push(issue(
                    item["number"].as_u64().unwrap_or(0),
                    s(&item["title"]),
                    labels,
                    item["comments"].as_u64().unwrap_or(0),
                    &s(&item["updated_at"]),
                    s(&item["body"]),
                    s(&item["html_url"]),
                    closed,
                ));
            }
        }
        Kind::GitLab => {
            let state = if closed { "closed" } else { "opened" };
            let list = site.json(
                "GET",
                &format!(
                    "{api}/projects/{}/issues?state={state}&per_page=30",
                    repo.project
                ),
                None,
            )?;
            for item in list.as_array().into_iter().flatten() {
                let labels: Vec<String> = item["labels"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(s)
                    .collect();
                out.push(issue(
                    item["iid"].as_u64().unwrap_or(0),
                    s(&item["title"]),
                    labels,
                    item["user_notes_count"].as_u64().unwrap_or(0),
                    &s(&item["updated_at"]),
                    s(&item["description"]),
                    s(&item["web_url"]),
                    closed,
                ));
            }
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn issue(
    number: u64,
    title: String,
    labels: Vec<String>,
    comments: u64,
    updated: &str,
    body: String,
    url: String,
    closed: bool,
) -> Item {
    let mut meta = labels;
    meta.push(format!("комментариев: {comments}"));
    let body: String = body.trim().chars().take(400).collect();
    Item {
        id: number.to_string(),
        number: format!("#{number}"),
        title,
        meta: meta.join(" · "),
        state: if closed {
            "accent".into()
        } else {
            String::new()
        },
        date: date(updated),
        body,
        url,
    }
}

pub fn set_issue(site: &Site, repo: &Repo, number: &str, close: bool) -> Result<(), String> {
    let api = site.api();
    match site.kind {
        Kind::GitHub => site.json(
            "PATCH",
            &format!("{api}/repos/{}/issues/{number}", repo.id),
            Some(&json!({"state": if close { "closed" } else { "open" }})),
        ),
        Kind::GitLab => site.json(
            "PUT",
            &format!("{api}/projects/{}/issues/{number}", repo.project),
            Some(&json!({"state_event": if close { "close" } else { "reopen" }})),
        ),
    }
    .map(|_| ())
}

pub fn create_issue(site: &Site, repo: &Repo, title: &str) -> Result<u64, String> {
    let api = site.api();
    match site.kind {
        Kind::GitHub => site
            .json(
                "POST",
                &format!("{api}/repos/{}/issues", repo.id),
                Some(&json!({"title": title})),
            )
            .map(|v| v["number"].as_u64().unwrap_or(0)),
        Kind::GitLab => site
            .json(
                "POST",
                &format!("{api}/projects/{}/issues", repo.project),
                Some(&json!({"title": title})),
            )
            .map(|v| v["iid"].as_u64().unwrap_or(0)),
    }
}

pub fn runs(site: &Site, repo: &Repo) -> Result<Vec<Item>, String> {
    let api = site.api();
    let mut out = Vec::new();
    match site.kind {
        Kind::GitHub => {
            let list = site.json(
                "GET",
                &format!("{api}/repos/{}/actions/runs?per_page=20", repo.id),
                None,
            )?;
            for run in list["workflow_runs"].as_array().into_iter().flatten() {
                let state = if run["status"] == "completed" {
                    s(&run["conclusion"])
                } else {
                    s(&run["status"])
                };
                out.push(Item {
                    id: run["id"].as_u64().unwrap_or(0).to_string(),
                    number: format!("#{}",run["run_number"].as_u64().unwrap_or_default()),
                    title: s(&run["display_title"]),
                    meta: format!("{} · {}", s(&run["name"]), s(&run["head_branch"])),
                    state: rollup(&state).to_owned(),
                    date: date(run["created_at"].as_str().unwrap_or_default()),
                    body: String::new(),
                    url: s(&run["html_url"]),
                });
            }
        }
        Kind::GitLab => {
            let list = site.json(
                "GET",
                &format!("{api}/projects/{}/pipelines?per_page=20", repo.project),
                None,
            )?;
            for run in list.as_array().into_iter().flatten() {
                let id = run["id"].as_u64().unwrap_or(0);
                out.push(Item {
                    id: id.to_string(),
                    number: format!("#{id}"),
                    title: s(&run["ref"]),
                    meta: s(&run["source"]),
                    state: rollup(&s(&run["status"])).to_owned(),
                    date: date(run["created_at"].as_str().unwrap_or_default()),
                    body: String::new(),
                    url: s(&run["web_url"]),
                });
            }
        }
    }
    Ok(out)
}

pub fn new_repo(site: &Site, name: &str) -> Result<String, String> {
    let api = site.api();
    match site.kind {
        Kind::GitHub => site
            .json(
                "POST",
                &format!("{api}/user/repos"),
                Some(&json!({"name": name, "private": true, "auto_init": true})),
            )
            .map(|v| s(&v["full_name"])),
        Kind::GitLab => site
            .json(
                "POST",
                &format!("{api}/projects"),
                Some(
                    &json!({"name": name, "visibility": "private", "initialize_with_readme": true}),
                ),
            )
            .map(|v| s(&v["path_with_namespace"])),
    }
}

pub fn web(site: &Site, repo: &Repo) -> String {
    if repo.web.is_empty() {
        format!("{}/{}", site.web, encode(&repo.id))
    } else {
        repo.web.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_summary() {
        assert_eq!(summary(&[]), "");
        assert_eq!(summary(&["success", "skipped"]), "ok");
        assert_eq!(summary(&["success", "failure"]), "fail");
        assert_eq!(summary(&["success", "in_progress"]), "pending");
        assert_eq!(summary(&["failed"]), "fail");
    }

    #[test]
    fn issues_keep_labels_comments_and_short_body() {
        let item = issue(
            57,
            "Поиск".into(),
            vec!["bug".into()],
            2,
            "2026-11-30T10:00:00Z",
            "x".repeat(1000),
            "https://github.com/a/b/issues/57".into(),
            false,
        );
        assert_eq!(item.number, "#57");
        assert_eq!(item.meta, "bug · комментариев: 2");
        assert_eq!(item.date, "30.11.2026");
        assert_eq!(item.body.chars().count(), 400);
    }
}
