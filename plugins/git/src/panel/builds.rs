use super::*;

pub(super) struct Action {
    site: Site,
    repo: String,
    id: String,
    action: String,
}

fn url(site: &Site, repo: &Repo, id: &str, action: &str) -> Result<String, String> {
    if id.parse::<u64>().unwrap_or_default() == 0 {
        return Err("Неверный номер сборки".into());
    }
    let base = match site.kind {
        Kind::GitHub => format!("{}/repos/{}/actions", site.api(), repo.id),
        Kind::GitLab => format!("{}/projects/{}", site.api(), repo.project),
    };
    match (site.kind, action) {
        (Kind::GitHub, "logs") => Ok(format!("{base}/runs/{id}/jobs?per_page=100")),
        (Kind::GitLab, "logs") => Ok(format!("{base}/pipelines/{id}/jobs?per_page=100")),
        (Kind::GitHub, "trace") => Ok(format!("{base}/jobs/{id}/logs")),
        (Kind::GitLab, "trace") => Ok(format!("{base}/jobs/{id}/trace")),
        (Kind::GitHub, "retry") => Ok(format!("{base}/runs/{id}/rerun")),
        (Kind::GitHub, "cancel") => Ok(format!("{base}/runs/{id}/cancel")),
        (Kind::GitLab, "retry" | "cancel") => Ok(format!("{base}/pipelines/{id}/{action}")),
        _ => Err("Действие недоступно".into()),
    }
}

fn operation(kind: Kind, state: &str) -> Option<(&'static str, &'static str)> {
    match (kind, state) {
        (_, "pending") => Some(("cancel", "Отменить сборку")),
        (Kind::GitHub, _) => Some(("retry", "Запустить заново")),
        (Kind::GitLab, "fail") => Some(("retry", "Повторить сбойные задания")),
        _ => None,
    }
}

impl Panel {
    pub(super) fn run_buttons(&self, r: &Item, name: &str) -> Value {
        let mut buttons = vec![json!({"id":"logs","label":"Логи заданий"})];
        if let Some((action, label)) = operation(
            if name == "GitHub" {
                Kind::GitHub
            } else {
                Kind::GitLab
            },
            &r.state,
        ) {
            buttons.push(json!({"id":action,"label":label}));
        }
        buttons.push(json!({"id":"web","label":format!("Открыть на {name}")}));
        Value::Array(buttons)
    }

    pub(super) fn reload_runs(&mut self) -> Result<(), String> {
        let (site, repo) = self.repository().ok_or("Нет подключения")?;
        self.working("Обновляю сборки…");
        self.runs = pages::runs(&site, &repo)?;
        Ok(())
    }

    pub(super) fn build_action(&mut self, card: &str, action: &str) -> Result<(), String> {
        let (site, repo) = self.repository().ok_or("Нет подключения")?;
        let run = self
            .runs
            .iter()
            .find(|r| r.id == card)
            .ok_or("Обновите список сборок")?;
        if action == "logs" {
            let data = site.json("GET", &url(&site, &repo, card, action)?, None)?;
            let list = if site.kind == Kind::GitHub {
                &data["jobs"]
            } else {
                &data
            };
            self.jobs = list
                .as_array()
                .ok_or("Список заданий недоступен")?
                .iter()
                .filter_map(|j| {
                    let id = j["id"].as_u64()?;
                    let state = j["conclusion"]
                        .as_str()
                        .or_else(|| j["status"].as_str())
                        .unwrap_or_default();
                    Some((id.to_string(), format!("{} · {state}", j["name"].as_str()?)))
                })
                .collect();
            if self.jobs.is_empty() {
                return Err("У сборки пока нет заданий".into());
            }
            self.job_run = card.into();
            let names = self
                .jobs
                .iter()
                .map(|(_, name)| name.as_str())
                .collect::<Vec<_>>();
            return host::pick("job_log", &format!("Логи · {} · #{card}", repo.id), &names);
        }
        let (_, label) = operation(site.kind, &run.state)
            .filter(|(op, _)| *op == action)
            .ok_or("Обновите список сборок")?;
        let title = format!(
            "{label}? {} · {} · {} · #{card}",
            repo.id, run.meta, run.title
        );
        self.pending_build = Some(Action {
            site,
            repo: repo.id,
            id: card.into(),
            action: action.into(),
        });
        host::pick("confirm_build", &title, &[label, "Назад"])
    }

    pub(super) fn confirm_build(&mut self, index: Option<usize>) -> Result<(), String> {
        let pending = self.pending_build.take();
        if index != Some(0) {
            return Ok(());
        }
        let p = pending.ok_or("Выберите сборку заново")?;
        let (site, repo) = self.repository().ok_or("Нет подключения")?;
        if site != p.site
            || repo.id != p.repo
            || !self.runs.iter().any(|r| {
                r.id == p.id && operation(site.kind, &r.state).is_some_and(|(op, _)| op == p.action)
            })
        {
            return Err("Репозиторий или состояние сборки изменилось".into());
        }
        let target = url(&site, &repo, &p.id, &p.action)?;
        site.json("POST", &target, Some(&json!({})))?;
        self.notice = format!("Запрос по сборке #{} принят", p.id);
        self.reload_runs()
    }

    pub(super) fn job_log(&mut self, index: Option<usize>) -> Result<(), String> {
        let Some(index) = index else { return Ok(()) };
        let (site, repo) = self.repository().ok_or("Нет подключения")?;
        let (id, _) = self.jobs.get(index).ok_or("Выберите задание заново")?;
        let accept = if site.kind == Kind::GitHub {
            "application/vnd.github+json"
        } else {
            "text/plain"
        };
        let text = site.call("GET", &url(&site, &repo, id, "trace")?, None, accept)?;
        if text.is_empty() {
            return Err("Лог пока пуст".into());
        }
        let mut log = text.chars().take(500_000).collect::<String>();
        if log.len() < text.len() {
            log.push_str("\n… Показано начало журнала. Полная версия доступна на сайте.")
        }
        host::open_tab(&format!("{}-{id}.log", self.job_run), &log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn action_targets_and_provider_limits() {
        let repo = Repo {
            id: "org/repo".into(),
            project: "org%2Frepo".into(),
            ..Default::default()
        };
        let gh = Site::github();
        let gl = Site::gitlab("https://gitlab.com");
        assert_eq!(
            url(&gh, &repo, "42", "retry").unwrap(),
            "https://api.github.com/repos/org/repo/actions/runs/42/rerun"
        );
        assert!(
            url(&gl, &repo, "17", "trace")
                .unwrap()
                .ends_with("/projects/org%2Frepo/jobs/17/trace")
        );
        assert!(url(&gh, &repo, "a/b", "cancel").is_err());
        assert!(operation(Kind::GitLab, "ok").is_none());
        assert_eq!(operation(Kind::GitHub, "pending").unwrap().0, "cancel");
        assert_eq!(operation(Kind::GitLab, "fail").unwrap().0, "retry");
    }

    #[test]
    fn confirmation_is_scoped_and_consumed() {
        let mut p = Panel {
            screen: Screen::Remote,
            edit: Some(Edit::default()),
            ..Default::default()
        };
        p.pending_build = Some(Action {
            site: Site::github(),
            repo: "other".into(),
            id: "1".into(),
            action: "cancel".into(),
        });
        assert!(p.confirm_build(Some(0)).unwrap_err().contains("изменилось"));
        assert!(p.pending_build.is_none());
        assert!(p.confirm_build(None).is_ok());
    }
}
