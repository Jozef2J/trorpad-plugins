use super::*;
use forge::encode_all;
use std::collections::HashSet;

fn line(value: &Value) -> String {
    value
        .as_str()
        .unwrap_or_default()
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|&ch| ch != '\0')
        .take(300)
        .collect()
}

fn commit(kind: Kind, c: &Value) -> Option<Value> {
    let (id, parents, author, date, title) = match kind {
        Kind::GitHub => (
            &c["sha"],
            &c["parents"],
            &c["commit"]["author"]["name"],
            &c["commit"]["author"]["date"],
            &c["commit"]["message"],
        ),
        Kind::GitLab => (
            &c["id"],
            &c["parent_ids"],
            &c["author_name"],
            &c["committed_date"],
            &c["title"],
        ),
    };
    let id = id.as_str().filter(|s| history::object(s))?;
    let parents = parents
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["sha"].as_str().or_else(|| v.as_str()))
        .filter(|s| history::object(s))
        .collect::<Vec<_>>()
        .join(" ");
    Some(
        json!({"id":id,"parents":parents,"author":line(author),"date":forge::date(&line(date)),"label":line(title)}),
    )
}

fn graph(rows: &[Value], branch: &str, filtered: bool) -> Vec<Value> {
    let loaded: HashSet<_> = rows.iter().filter_map(|v| v["id"].as_str()).collect();
    let mut raw = String::new();
    for (i, c) in rows.iter().enumerate() {
        let field = |k: &str| c[k].as_str().unwrap_or_default();
        let id = field("id");
        let parents = field("parents")
            .split_ascii_whitespace()
            .filter(|p| !filtered || loaded.contains(p))
            .collect::<Vec<_>>()
            .join(" ");
        let refs = if i == 0 && !filtered {
            format!("HEAD -> {branch}")
        } else {
            String::new()
        };
        for f in [
            id,
            &parents,
            &id[..8],
            field("author"),
            field("date"),
            &refs,
            field("label"),
        ] {
            raw.push_str(f);
            raw.push('\0');
        }
    }
    let mut result = history::parse(&raw);
    if filtered {
        for (row, original) in result.iter_mut().zip(rows) {
            row["parents"] = original["parents"].clone();
        }
    }
    result
}

fn preview_diff(path: &str, old: &str, new: &str) -> String {
    if old == new {
        return "Нет изменений".into();
    }
    let a: Vec<_> = old.split_inclusive('\n').collect();
    let b: Vec<_> = new.split_inclusive('\n').collect();
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let deleted = &a[prefix..a.len() - suffix];
    let added = &b[prefix..b.len() - suffix];
    let range = |n: usize| format!("{},{}", prefix + usize::from(n != 0), n);
    let mut diff = format!(
        "--- a/{path}\n+++ b/{path}\n@@ -{} +{} @@\n",
        range(deleted.len()),
        range(added.len())
    );
    for (sign, lines) in [('-', deleted), ('+', added)] {
        for s in lines {
            diff.push(sign);
            diff.push_str(s);
            if !s.ends_with('\n') {
                diff.push_str("\n\\ No newline at end of file\n");
            }
        }
    }
    diff
}

impl Edit {
    pub(super) fn checked<'a>(&self, hash: &'a str) -> Result<&'a str, String> {
        if history::object(hash) && self.history.iter().any(|c| c["id"] == hash) {
            Ok(hash)
        } else {
            Err("Обновите историю коммитов".into())
        }
    }

    fn api_root(&self) -> String {
        match self.site.kind {
            Kind::GitHub => format!("{}/repos/{}", self.site.api(), self.repo.id),
            Kind::GitLab => format!(
                "{}/projects/{}/repository",
                self.site.api(),
                self.repo.project
            ),
        }
    }

    fn history_url(&self, path: &str, page: usize) -> String {
        let key = if self.site.kind == Kind::GitHub {
            "sha"
        } else {
            "ref_name"
        };
        let mut url = format!(
            "{}/commits?{key}={}&per_page=50&page={page}",
            self.api_root(),
            encode_all(&self.branch)
        );
        if !path.is_empty() {
            url.push_str(&format!("&path={}", encode_all(path)))
        }
        url
    }

    pub(super) fn inspect(&self, id: &str, v: &Value) -> Result<(), String> {
        let field = |k: &str| v[k].as_str().unwrap_or_default();
        let (from, to) = match id {
            "compare_branch" => {
                let name = field("branch");
                if !self.branches.iter().any(|b| b == name) {
                    return Err("Обновите список веток".into());
                }
                (self.branch.as_str(), name)
            }
            "compare" => (self.checked(field("from"))?, self.checked(field("hash"))?),
            _ => ("", self.checked(field("hash"))?),
        };
        let root = self.api_root();
        let from = encode_all(from);
        let to = encode_all(to);
        let files = id == "revision_files";
        let mut content = String::new();
        match self.site.kind {
            Kind::GitHub => {
                let url = if from.is_empty() {
                    format!("{root}/commits/{to}")
                } else {
                    format!("{root}/compare/{from}...{to}")
                };
                if files {
                    let data = self
                        .site
                        .json("GET", &format!("{url}?per_page=100"), None)?;
                    for file in data["files"].as_array().ok_or("Список файлов недоступен")?
                    {
                        content.push_str(&format!(
                            "{}\t{}\n",
                            line(&file["status"]),
                            line(&file["filename"])
                        ));
                    }
                } else {
                    content = self
                        .site
                        .call("GET", &url, None, "application/vnd.github.diff")?
                }
            }
            Kind::GitLab => {
                let url = if from.is_empty() {
                    format!("{root}/commits/{to}/diff?per_page=100")
                } else {
                    format!("{root}/compare?from={from}&to={to}")
                };
                let data = self.site.json("GET", &url, None)?;
                let list = if from.is_empty() {
                    &data
                } else {
                    &data["diffs"]
                };
                for file in list.as_array().ok_or("Сравнение недоступно")? {
                    let old = line(&file["old_path"]);
                    let new = line(&file["new_path"]);
                    if files {
                        content.push_str(&format!("{old} → {new}\n"))
                    } else {
                        content.push_str(&format!(
                            "--- a/{old}\n+++ b/{new}\n{}\n",
                            file["diff"].as_str().unwrap_or_default()
                        ))
                    }
                }
            }
        }
        let title = if files { "files.txt" } else { "changes.diff" };
        if content.is_empty() {
            content = "Нет изменений".into()
        }
        host::open_tab(
            &format!("{}-{title}", to.chars().take(12).collect::<String>()),
            &content,
        )
    }

    pub(super) fn preview(&self, path: &str) -> Result<(), String> {
        let text = self.queue.get(path).ok_or("Нет правок файла")?;
        let old = forge::read(&self.site, &self.repo, &self.branch, path)?;
        host::open_tab(
            &format!("{}.diff", path.rsplit('/').next().unwrap_or("changes")),
            &preview_diff(path, &old, text),
        )
    }
}

impl Panel {
    pub(super) fn online_history(&mut self, path: &str, more: bool) -> Result<(), String> {
        self.switch_to("graph");
        self.working("Загружаю историю…");
        let e = self.edit.as_mut().ok_or("Нет репозитория")?;
        if !more {
            e.scope = path.into();
            e.history.clear();
            e.page = 0;
            e.more = false;
        } else if !e.more || path != e.scope {
            return Ok(());
        }
        let next = e.page + 1;
        let data = e.site.json("GET", &e.history_url(path, next), None)?;
        let list = data.as_array().ok_or("История недоступна")?;
        let mut seen: HashSet<String> = e
            .history
            .iter()
            .filter_map(|r| r["id"].as_str().map(str::to_owned))
            .collect();
        e.history.extend(
            list.iter()
                .filter_map(|v| commit(e.site.kind, v))
                .filter(|r| seen.insert(line(&r["id"]))),
        );
        e.history = graph(&e.history, &e.branch, !path.is_empty());
        e.page = next;
        e.more = list.len() == 50 && next < 24;
        Ok(())
    }

    pub(super) fn change_online_branch(&mut self, name: &str) -> Result<(), String> {
        let e = self.edit.as_mut().ok_or("Нет репозитория")?;
        if !e.queue.is_empty() {
            return Err("Сначала отправьте или отмените правки".into());
        }
        let files = forge::files(&e.site, &e.repo, name)?;
        e.files = files.paths;
        e.modes = files.modes;
        e.branch = name.into();
        e.history.clear();
        e.scope.clear();
        e.page = 0;
        e.more = false;
        self.reset_browser("files");
        if files.truncated {
            self.notice = "Показана только часть файлов".into()
        }
        self.reload_pinned()
    }

    pub(super) fn create_online_branch(&mut self, name: &str) -> Result<(), String> {
        let (key, from) = self.pending_branch.take().ok_or("Выберите ветку заново")?;
        let e = self.edit.as_mut().ok_or("Нет репозитория")?;
        if e.key() != key || self.screen != Screen::Remote {
            return Err("Репозиторий изменился".into());
        }
        if !e.queue.is_empty() {
            return Err("Сначала отправьте или отмените правки".into());
        }
        if name.is_empty()
            || name.starts_with('-')
            || name.starts_with("refs/")
            || name.contains("..")
            || name.chars().any(|c| c.is_whitespace() || c.is_control())
            || e.branches.iter().any(|s| s == name)
        {
            return Err("Введите новое имя ветки".into());
        }
        let root = e.api_root();
        match e.site.kind {
            Kind::GitHub => {
                let sha = if history::object(&from) {
                    from
                } else {
                    let data = e.site.json(
                        "GET",
                        &format!("{root}/git/ref/heads/{}", forge::encode(&from)),
                        None,
                    )?;
                    data["object"]["sha"]
                        .as_str()
                        .filter(|s| history::object(s))
                        .ok_or("Ветка недоступна")?
                        .to_owned()
                };
                e.site.json(
                    "POST",
                    &format!("{root}/git/refs"),
                    Some(&json!({"ref":format!("refs/heads/{name}"),"sha":sha})),
                )?;
            }
            Kind::GitLab => {
                e.site.json(
                    "POST",
                    &format!("{root}/branches"),
                    Some(&json!({"branch":name,"ref":from})),
                )?;
            }
        }
        e.branches.push(name.into());
        self.change_online_branch(name)
            .map_err(|s| format!("Ветка создана, но не удалось переключиться. {s}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_adapters_and_file_filter() {
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        let c = "c".repeat(40);
        let merge = commit(
            Kind::GitHub,
            &json!({"sha":a,"parents":[{"sha":b},{"sha":c}],"commit":{"message":"Merge\nbody"}}),
        )
        .unwrap();
        let parent = commit(
            Kind::GitLab,
            &json!({"id":b,"parent_ids":[],"title":"Base"}),
        )
        .unwrap();
        let rows = vec![merge, parent];
        let all = graph(&rows, "main", false);
        assert_eq!(all[0]["routes"], json!([0, 1]));
        assert_eq!(all[0]["label"], "Merge");
        assert_eq!(all[0]["head"], true);
        let file = graph(&rows, "main", true);
        assert_eq!(file[0]["routes"], json!([0]));
        assert_eq!(file[0]["parents"], rows[0]["parents"]);
        assert_eq!(file[0]["head"], false);
        let e = Edit {
            site: Site::gitlab("https://gitlab.com"),
            branch: "feature/a".into(),
            history: all,
            ..Default::default()
        };
        assert!(
            e.history_url("a/b #", 2)
                .ends_with("?ref_name=feature%2Fa&per_page=50&page=2&path=a%2Fb%20%23")
        );
        assert!(e.checked(&a).is_ok());
        assert!(e.checked(&c).is_err());
    }
    #[test]
    fn queued_preview_and_branch_guard() {
        assert_eq!(
            preview_diff("f", "a\nc\n", "a\nb\nc\n"),
            "--- a/f\n+++ b/f\n@@ -1,0 +2,1 @@\n+b\n"
        );
        let mut p = Panel {
            screen: Screen::Remote,
            edit: Some(Edit {
                queue: BTreeMap::from([("f".into(), "content".into())]),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(p.change_online_branch("next").is_err());
    }
}
