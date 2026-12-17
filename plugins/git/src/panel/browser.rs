use super::*;

impl Edit {
    pub(super) fn key(&self) -> String {
        format!("{}:{}:{}", self.site.web, self.site.secret, self.prefix())
    }
}

impl Panel {
    pub(super) fn remote_spec(&self) -> Value {
        let Some(edit) = &self.edit else {
            return json!({"type": "remote"});
        };
        let name = edit.site.kind.name();
        let count = edit.queue.len();
        let mut spec = json!({
            "type": "remote",
            "repo": {"name":edit.repo.id,"note":name,"back":true,"back_hint":"К списку репозиториев","web_hint":format!("Открыть на {name}")},
            "root":edit.key(),
            "location":name,
            "graph":if self.tab=="graph" {&edit.history[..]} else {&[]},
            "scope":edit.scope,
            "more":edit.more,
            "tag": format!("на {name}"),
            "branch": edit.branch,
            "branches": edit.branches,
            "back_hint": "К списку репозиториев",
            "files": if self.tab=="files" {&edit.files[..]} else {&[]},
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
        });
        self.navigation(&mut spec, count, true);
        spec
    }

    pub(super) fn repository(&self) -> Option<(Site, Repo)> {
        match self.screen {
            Screen::Remote => self.edit.as_ref().map(|e| (e.site.clone(), e.repo.clone())),
            Screen::Repo => self.local(),
            _ => None,
        }
    }

    pub(super) fn active_branch(&self) -> &str {
        if self.screen == Screen::Remote {
            self.edit.as_ref().map_or("", |e| e.branch.as_str())
        } else {
            &self.status.branch
        }
    }

    pub(super) fn navigation(&self, spec: &mut Value, changes: usize, connected: bool) {
        let mut tabs = vec![
            json!({"id":"files","label":"Файлы"}),
            json!({"id":"changes","label":"Изменения","count":changes}),
            json!({"id":"graph","label":"Граф"}),
            json!({"id":"branches","label":"Ветки"}),
        ];
        if connected {
            tabs.extend([
                json!({"id":"pulls","label":"Запросы","count":if self.closed_for("pulls") {0}else{self.pulls.len()}}),
                json!({"id":"issues","label":"Задачи","count":if self.closed_for("issues") {0}else{self.issues.len()}}),
                json!({"id":"runs","label":"Сборки","dot":self.runs.first().map(|r|r.state.as_str()).unwrap_or_default()}),
            ]);
        }
        for item in &mut tabs {
            if let Some(tab) = item["id"].as_str() {
                item["panel"] = json!(format!("git-{tab}"));
            }
        }
        spec["browser"] = json!(true);
        spec["tabs"] = json!(tabs);
        spec["tab"] = json!(self.tab);
        if connected && matches!(self.tab.as_str(), "pulls" | "issues" | "runs") {
            spec["page"] = self.page_spec();
        }
    }

    pub(super) fn reset_browser(&mut self, tab: &str) {
        self.tab = tab.into();
        self.pages.clear();
        self.home = None;
        self.closed = false;
        self.card.clear();
        self.files.clear();
        self.pulls.clear();
        self.issues.clear();
        self.runs.clear();
        self.pending_merge = None;
        self.pending_branch = None;
        self.worktrees = Value::Null;
        self.tree_root = None;
        self.pending_build = None;
        self.jobs.clear();
        self.job_run.clear();
    }

    pub(super) fn local_files(&mut self) -> Result<(), String> {
        self.files.clear();
        let raw = git(&[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])?;
        let mut files: Vec<_> = raw
            .split_terminator('\0')
            .filter(|f| !f.is_empty())
            .map(str::to_owned)
            .collect();
        forge::sort_paths(&mut files);
        files.dedup();
        self.files = files;
        Ok(())
    }

    pub(super) fn select_tab(&mut self, tab: &str) -> Result<(), String> {
        let remote = self.screen == Screen::Remote;
        self.switch_to(tab);
        match tab {
            "files" if !remote => self.local_files(),
            "graph" if remote => self.online_history("", false),
            "branches" if remote => {
                let e = self.edit.as_mut().ok_or("Нет репозитория")?;
                e.branches = forge::branches(&e.site, &e.repo)?;
                Ok(())
            }
            "branches" => self.load_trees(),
            "runs" => self.reload_runs(),
            "issues" | "pulls" => {
                let (site, repo) = self.repository().ok_or("Нет подключения")?;
                self.working("Обновляю…");
                if tab == "issues" {
                    self.issues.clear();
                    self.issues = pages::issues(&site, &repo, self.closed)?;
                } else {
                    self.pulls.clear();
                    self.pulls = pages::pulls(&site, &repo, self.closed)?;
                    self.load_detail();
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub(super) fn remote_event(&mut self, id: &str, v: &Value) -> Result<(), String> {
        if let Some(r) = self.page_event(id, v) {
            return r;
        }
        let field = |k: &str| v[k].as_str().unwrap_or_default();
        let edit = self.edit.as_ref().ok_or("Нет репозитория")?;
        match id {
            "back" => {
                self.screen = Screen::Repos;
                self.reset_browser("changes");
                if !self.loaded {
                    self.load_repos();
                }
                Ok(())
            }
            "refresh" => match self.tab.as_str() {
                "runs" => self.reload_runs(),
                "issues" | "pulls" => {
                    self.refresh_pages();
                    Ok(())
                }
                "graph" => self.online_history(&edit.scope.clone(), false),
                _ => self.load_files(),
            },
            "branch" => {
                let name = field("name");
                if !edit.branches.iter().any(|b| b == name) {
                    return Err("Обновите список веток".into());
                }
                self.change_online_branch(name)
            }
            "new_branch" | "from_revision" => {
                let from = if id == "new_branch" {
                    &edit.branch
                } else {
                    edit.checked(field("hash"))?
                };
                self.pending_branch = Some((edit.key(), from.to_string()));
                host::prompt(
                    "online_branch",
                    &format!("Создать ветку в {} от {from}", edit.repo.id),
                    "",
                )
            }
            "history_file" => self.online_history(field("path"), false),
            "history_more" => self.online_history(&edit.scope.clone(), true),
            "compare_branch" | "revision" | "compare" | "revision_files" => edit.inspect(id, v),
            "open" => self.open_remote_file(field("path")),
            "queued_diff" => edit.preview(field("path")),
            "commit" => {
                self.send_edits(field("message"), v["target"].as_u64().unwrap_or(1) as usize)
            }
            "discard" => host::pick(
                "discard_queue",
                "Убрать все правки из очереди отправки?",
                &["Убрать", "Отмена"],
            ),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_without_local_root_exposes_every_tab() {
        let mut panel = Panel {
            screen: Screen::Remote,
            edit: Some(Edit {
                branch: "online".into(),
                site: Site::gitlab("https://gitlab.com"),
                repo: Repo {
                    id: "team/project".into(),
                    ..Default::default()
                },
                ..Default::default()
            }),
            ..Default::default()
        };
        panel.status.branch = "local".into();
        assert_eq!(panel.active_branch(), "online");
        assert_eq!(panel.repository().unwrap().1.id, "team/project");
        panel.tab = "pulls".into();
        panel.pulls.push(Pull {
            branch: "topic".into(),
            ..Default::default()
        });
        let spec = panel.remote_spec();
        assert_eq!(spec["tabs"].as_array().unwrap().len(), 7);
        assert!(!spec["page"].to_string().contains("checkout"));
        panel.reset_browser("files");
        assert!(panel.pulls.is_empty());
        assert!(panel.remote_spec().get("page").is_none());
    }
}
