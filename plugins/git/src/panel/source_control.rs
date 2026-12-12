use super::*;
impl Panel {
    pub(super) fn scm_spec(&self) -> Value {
        if let Some(problem) = &self.problem {
            return json!({"type": "scm", "problem": problem, "problem_actions": [{"id": "refresh", "label": "Обновить"}]});
        }
        let files = |list: &[Change]| -> Vec<Value> {
            list.iter()
                .map(|c| json!({"path": c.path, "status": c.code.to_string()}))
                .collect()
        };
        let commit_label = if self.status.conflicts.is_empty()
            && self.status.staged.is_empty()
            && !self.status.changed.is_empty()
        {
            "Зафиксировать всё"
        } else {
            "Зафиксировать"
        };
        let mut sections: Vec<Value> = Vec::new();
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
            "root": self.root,
            "graph": self.log,
            "scope": self.file_log,
            "more": self.log.len() == self.depth && self.depth < 1200,
            "stashes":self.stashes,
            "patch":self.patch,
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
            "commits": self.counts.get(&self.root).copied().unwrap_or_default(),
            "operation":self.operation,
            "plan":self.plan,
            "conflict":self.conflict,
            "groups": [
                {"id": "conflict", "title": "Конфликты", "files": files(&self.status.conflicts)},
                {"id": "staged", "title": "Подготовлено", "files": files(&self.status.staged)},
                {"id": "changes", "title": "Изменения", "empty": "Нет изменений", "files": files(&self.status.changed)},
            ],
            "sections": sections,
            "menu": [
                {"id": "fetch", "label": "Получить сведения с сервера (fetch)"},
                {"id": "stash", "label": "Спрятать изменения (stash)"},
                {"id": "stash_pop", "label": "Вернуть спрятанные изменения"},
                {"id": "new_branch", "label": "Новая ветка…"},
                {"id": "choose_folder", "label": "Открыть другой проект…"},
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
            let changes =
                self.status.staged.len() + self.status.changed.len() + self.status.conflicts.len();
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
}
