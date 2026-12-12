use super::*;

fn annotation(raw: &str, date: &str) -> Option<String> {
    let hash = raw.split_ascii_whitespace().next()?;
    if !history::object(hash) {
        return None;
    }
    if hash.bytes().all(|c| c == b'0') {
        return Some("Ещё не в коммите".into());
    }
    let field = |name: &str| raw.lines().find_map(|l| l.strip_prefix(name));
    let author = field("author ")?;
    let summary = field("summary ")
        .unwrap_or_default()
        .chars()
        .take(240)
        .collect::<String>();
    let short = &hash[..8];
    Some(format!("{author} · {} · {short}\n{summary}", date.trim()))
}

impl Panel {
    pub(super) fn blame(&self, params: &Value) -> Result<(), String> {
        let clear = || host::clear_decorations("git-blame");
        if self.screen == Screen::Remote
            || params["dirty"] == true
            || !host::setting::<bool>("blame").unwrap_or(true)
        {
            return clear();
        }
        let info = host::info()?;
        let Some(path) = info.path.filter(|x| !x.is_empty() && !x.contains("://")) else {
            return clear();
        };
        if info.root.is_none()
            || info.line == 0
            || params["line"] != info.line
            || params["path"] != path
        {
            return clear();
        }
        let range = format!("{0},{0}", info.line);
        let Ok(data) = git(&[
            "blame",
            "--porcelain",
            "--no-textconv",
            "-L",
            &range,
            "--",
            &path,
        ]) else {
            return clear();
        };
        let Some(hash) = data
            .split_ascii_whitespace()
            .next()
            .filter(|h| history::object(h))
        else {
            return clear();
        };
        let date = if hash.bytes().all(|c| c == b'0') {
            String::new()
        } else {
            let Ok(date) = git(&["show", "--no-patch", "--format=%as", hash, "--"]) else {
                return clear();
            };
            forge::date(date.trim())
        };
        let Some(message) = annotation(&data, &date) else {
            return clear();
        };
        let note = host::Decoration {
            kind: "after_line",
            line: Some(info.line),
            message,
            ..Default::default()
        };
        host::decorate("git-blame", &[note])
    }

    pub(super) fn load_trees(&mut self) -> Result<(), String> {
        self.worktrees = Value::Null;
        self.worktrees = call("scm_worktree", json!({"op":"list"}))?;
        Ok(())
    }

    pub(super) fn tree_action(&mut self, id: &str, value: &Value) -> Result<(), String> {
        if self.screen != Screen::Repo
            || self.tab != "branches"
            || host::info()?.root.as_deref() != Some(&self.root)
        {
            return Err("Обновите список рабочих папок".into());
        }
        match id {
            "worktree_new" => {
                self.tree_root = Some(self.root.clone());
                host::prompt(
                    "new_tree",
                    "Новая ветка и отдельная папка рядом с репозиторием",
                    "",
                )
            }
            "worktree_add" => {
                let branch = value["branch"].as_str().ok_or("Выберите ветку")?;
                if !self.branches.iter().any(|b| b == branch) {
                    return Err("Обновите ветки".into());
                }
                if let Some(row) = self
                    .worktrees
                    .as_array()
                    .and_then(|rows| rows.iter().find(|r| r["branch"] == branch))
                {
                    return self.open_folder(row["path"].as_str().ok_or("Папка недоступна")?);
                }
                self.add_tree(branch, false)
            }
            "worktree_open" | "worktree_remove" => {
                self.load_trees()?;
                let row = self
                    .worktrees
                    .as_array()
                    .and_then(|rows| rows.iter().find(|r| *r == value))
                    .ok_or("Обновите рабочие папки")?;
                let path = row["path"].as_str().ok_or("Папка недоступна")?;
                if id == "worktree_open" {
                    return self.open_folder(path);
                }
                self.worktrees = call(
                    "scm_worktree",
                    json!({"op":"remove","path":path,"head":row["head"]}),
                )?;
                Ok(())
            }
            _ => Err("Действие недоступно".into()),
        }
    }

    pub(super) fn add_tree(&mut self, branch: &str, create: bool) -> Result<(), String> {
        if create && self.tree_root.take().as_ref() != Some(&self.root) {
            return Err("Выберите репозиторий заново".into());
        }
        if branch.is_empty() {
            return Ok(());
        }
        if self.screen != Screen::Repo
            || self.tab != "branches"
            || host::info()?.root.as_deref() != Some(&self.root)
        {
            return Err("Обновите список рабочих папок".into());
        }
        self.worktrees = call(
            "scm_worktree",
            json!({"op":"add","branch":branch,"new":create}),
        )?;
        let row = self
            .worktrees
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["branch"] == branch))
            .ok_or("Обновите рабочие папки")?;
        self.open_folder(row["path"].as_str().ok_or("Папка недоступна")?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blame_handles_author_spaces_and_uncommitted_lines() {
        let input = format!(
            "{} 1 1 1\nauthor Ann Smith\nsummary Fix price\n\tprice",
            "a".repeat(40)
        );
        assert_eq!(
            annotation(&input, "03.01.2026").unwrap(),
            "Ann Smith · 03.01.2026 · aaaaaaaa\nFix price"
        );
        assert_eq!(annotation(&"0".repeat(40), "").unwrap(), "Ещё не в коммите");
        assert_eq!(annotation("invalid", ""), None);
    }
}
