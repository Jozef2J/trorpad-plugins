use super::*;

pub(super) fn object(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|c| c.is_ascii_hexdigit())
}

pub(super) fn parse(raw: &str) -> Vec<Value> {
    let mut tracks: Vec<String> = Vec::new();
    let mut rows = Vec::new();
    let mut fields = raw.split('\0');
    while let (
        Some(hash),
        Some(parents),
        Some(short),
        Some(author),
        Some(date),
        Some(refs),
        Some(subject),
    ) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) {
        if !object(hash) {
            break;
        }
        let free = |v: &mut Vec<String>| {
            if let Some(i) = v.iter().position(String::is_empty) {
                i
            } else {
                v.push(String::new());
                v.len() - 1
            }
        };
        let lane = tracks
            .iter()
            .position(|k| k == hash)
            .unwrap_or_else(|| free(&mut tracks));
        let incoming = !tracks[lane].is_empty();
        let joins: Vec<_> = tracks
            .iter()
            .enumerate()
            .filter(|(i, k)| *i != lane && *k == hash)
            .map(|(i, _)| i)
            .collect();
        for &idx in &joins {
            tracks[idx].clear();
        }
        tracks[lane].clear();
        let pass: Vec<_> = tracks
            .iter()
            .enumerate()
            .filter(|(_, k)| !k.is_empty())
            .map(|(i, _)| i)
            .collect();
        let mut routes = Vec::new();
        for (i, p) in parents
            .split_ascii_whitespace()
            .filter(|p| object(p))
            .enumerate()
        {
            let col = tracks
                .iter()
                .position(|k| k == p)
                .filter(|&j| i != 0 || j <= lane)
                .unwrap_or_else(|| if i == 0 { lane } else { free(&mut tracks) });
            tracks[col] = p.to_owned();
            routes.push(col);
        }
        let head = refs
            .split(", ")
            .any(|s| s == "HEAD" || s.starts_with("HEAD -> "));
        let refs = refs.replace("HEAD -> ", "");
        rows.push(json!({"id":hash,"parents":parents,"short":short,"author":author,"date":date,"refs":refs,
            "label":subject,"head":head,"joins":joins,"lane":lane,"incoming":incoming,"pass":pass,"routes":routes}));
    }
    rows
}

impl Panel {
    pub(super) fn read_history(&mut self) {
        self.depth = self.depth.clamp(100, 1200);
        let limit = format!("-{}", self.depth);
        let mut args = vec![
            "log",
            "--no-color",
            "--date-order",
            "--decorate=short",
            "--branches",
            "--tags",
            "--remotes",
            "HEAD",
            "-z",
            "--format=%H%x00%P%x00%h%x00%an%x00%ar%x00%D%x00%s",
            &limit,
        ];
        let path = format!(":(literal){}", self.file_log);
        if !self.file_log.is_empty() {
            args.extend(["--full-history", "--parents", "--", &path]);
        }
        self.log = git(&args).map(|s| parse(&s)).unwrap_or_default();
        self.stashes = git(&[
            "log",
            "-g",
            "-40",
            "--format=%H%x09%gd%x09%gs",
            "refs/stash",
        ])
        .unwrap_or_default()
        .lines()
        .filter_map(|s| {
            let mut p = s.splitn(3, '\t');
            Some(json!({"hash":p.next()?,"id":p.next()?,"title":p.next()?}))
        })
        .collect();
    }

    pub(super) fn unstage(&mut self, path: &str) -> Result<(), String> {
        let target = if path.is_empty() {
            ".".to_string()
        } else {
            format!(":(literal){path}")
        };
        if git(&["rev-parse", "--verify", "HEAD"]).is_ok() {
            git(&["restore", "--staged", "--", &target]).map(|_| ())
        } else {
            self.run(
                "убрать из индекса до первого коммита, оставить файлы на диске",
                &["rm", "--cached", "-r", "--", &target],
            )
        }
    }

    fn revision(&self, id: &str) -> Result<(), String> {
        if object(id) && self.log.iter().any(|r| r["id"] == id) {
            Ok(())
        } else {
            Err("Обновите историю коммитов".into())
        }
    }

    fn file_patch(&mut self, path: &str, staged: bool) -> Result<(), String> {
        self.patch = call("scm_patch", json!({"path":path,"staged":staged}))?;
        self.patch["selectable"]=json!(true);
        Ok(())
    }

    pub(super) fn history_event(&mut self, id: &str, value: &Value) -> Option<Result<(), String>> {
        let get = |k: &str| value[k].as_str().unwrap_or_default();
        let hash = get("hash");
        let path = get("path");
        let staged = value["staged"].as_bool().unwrap_or(false);
        if !matches!(id, "patch" | "patch_part" | "patch_close") {
            self.patch = Value::Null;
        }
        match id {
            "merge_open" => Some((|| {
                if !self.status.conflicts.iter().any(|c| c.path == path) {
                    return Err("Обновите список конфликтов".into());
                }
                self.conflict = call("scm_merge", json!({"path":path}))?;
                Ok(())
            })()),
            "merge_close" => {
                self.conflict = Value::Null;
                Some(Ok(()))
            }
            "merge_result" => Some((|| {
                if self.conflict["path"] != path
                    || value["stages"] != self.conflict["stages"]
                    || value["original"] != self.conflict["original"]
                {
                    return Err("Откройте конфликт заново".into());
                }
                call(
                    "scm_merge",
                    json!({"path":path,"state":self.conflict,"result":value["result"]}),
                )?;
                self.conflict = Value::Null;
                Ok(())
            })()),
            "plan_open" => Some((|| {
                self.revision(hash)?;
                self.plan = call("scm_rebase", json!({"op":"plan","base":hash}))?;
                Ok(())
            })()),
            "plan_close" => {
                self.plan = Value::Null;
                Some(Ok(()))
            }
            "plan_run" => Some((|| {
                if self.plan.is_null()
                    || self.plan["head"] != value["head"]
                    || self.plan["base"] != value["base"]
                {
                    return Err("Обновите план rebase".into());
                }
                let r = call("scm_rebase", value.clone());
                self.plan = Value::Null;
                r.map(|_| ())
            })()),
            "operation" => Some(call("scm_rebase", json!({"op":value["op"]})).map(|_| {
                self.conflict = Value::Null;
            })),
            "pair" => Some(call("scm_pair", json!({"path":path,"staged":staged})).map(|_| ())),
            "history_more" => {
                self.depth = (self.depth + 100).min(1200);
                Some(Ok(()))
            }
            "history_file" => {
                self.file_log = path.into();
                self.depth = 100;
                Some(Ok(()))
            }
            "patch_close" => {
                self.patch = Value::Null;
                Some(Ok(()))
            }
            "patch" => Some(self.file_patch(path, staged)),
            "patch_part" => Some((|| {
                let selected = &self.patch;
                if selected["path"] != path
                    || selected["staged"] != staged
                    || selected["key"] != value["key"]
                {
                    return Err("Обновите изменения".into());
                }
                let mut request=json!({"path":path,"staged":staged,"key":value["key"],"part":value["part"]});
                if let Some(lines)=value.get("lines"){
                    request["lines"]=lines.clone();
                }
                call("scm_patch",request)?;
                self.patch = Value::Null;
                Ok(())
            })()),
            "revision" | "compare" | "from_revision" | "checkout_revision" | "revision_files" => {
                Some((|| {
                    self.revision(hash)?;
                    match id {
                        "from_revision" => {
                            self.pending_ref = Some((self.root.clone(), hash.into()));
                            host::prompt("from_revision", "Создать ветку от коммита", "")
                        }
                        "checkout_revision" => self.run(
                            "перейти к выбранному коммиту без изменения веток",
                            &["switch", "--detach", hash],
                        ),
                        "compare" => {
                            let from = get("from");
                            self.revision(from)?;
                            let diff = git(&[
                                "diff",
                                "--no-color",
                                "--no-ext-diff",
                                "--no-textconv",
                                "--stat",
                                "--patch",
                                from,
                                hash,
                                "--",
                            ])?;
                            host::open_tab(&format!("{}..{}.diff", &from[..8], &hash[..8]), &diff)
                        }
                        "revision_files" => {
                            let stat = git(&[
                                "show",
                                "--format=fuller",
                                "--stat",
                                "--no-color",
                                "--diff-merges=first-parent",
                                hash,
                                "--",
                            ])?;
                            host::open_tab(&format!("{}.txt", &hash[..8]), &stat)
                        }
                        _ => {
                            let diff = git(&[
                                "show",
                                "--stat",
                                "--patch",
                                "--no-color",
                                "--no-ext-diff",
                                "--no-textconv",
                                "--diff-merges=first-parent",
                                hash,
                                "--",
                            ])?;
                            host::open_tab(&format!("{}.diff", &hash[..8]), &diff)
                        }
                    }
                })())
            }
            "merge_branch" | "compare_branch" => Some((|| {
                let name = get("branch");
                if !self.branches.iter().any(|b| b == name)
                    || name.starts_with('-')
                    || name == self.status.branch
                {
                    return Err("Выберите другую локальную ветку".into());
                }
                let reference = format!("refs/heads/{name}");
                if id == "merge_branch" {
                    self.run(
                        "объединить выбранную ветку с текущей",
                        &["merge", "--no-edit", &reference],
                    )
                } else {
                    let diff = git(&[
                        "diff",
                        "--no-ext-diff",
                        "--no-textconv",
                        "--stat",
                        "--patch",
                        "--no-color",
                        "HEAD",
                        &reference,
                        "--",
                    ])?;
                    host::open_tab("branches.diff", &diff)
                }
            })()),
            "stash_preview" | "stash_apply" => Some((|| {
                if !object(hash) || !self.stashes.iter().any(|s| s["hash"] == hash) {
                    return Err("Обновите список stash".into());
                }
                if id == "stash_apply" {
                    self.run(
                        "применить изменения, оставив запись в stash",
                        &["stash", "apply", hash],
                    )
                } else {
                    let diff = git(&[
                        "diff",
                        "--no-color",
                        "--no-ext-diff",
                        "--no-textconv",
                        &format!("{hash}^1"),
                        hash,
                        "--",
                    ])?;
                    host::open_tab("stash.diff", &diff)
                }
            })()),
            "ours" | "theirs" => {
                Some((|| {
                    if !self.status.conflicts.iter().any(|c| c.path == path) {
                        return Err("Обновите список конфликтов".into());
                    }
                    let side = if id == "ours" { "--ours" } else { "--theirs" };
                    self.run("заменить рабочую копию выбранной стороной конфликта, без добавления в индекс",&["checkout",side,"--",&format!(":(literal){path}")])
                })())
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_merge_records_join_the_existing_lane() {
        let ids: Vec<_> = (1..=4).map(|i| format!("{i:040x}")).collect();
        let line = |i: usize, parents: &str| {
            format!(
                "{}\0{}\0short\0dev\0today\0main\0subject\tα\0",
                ids[i], parents
            )
        };
        let raw = line(0, &format!("{} {}", ids[1], ids[2]))
            + &line(1, &ids[3])
            + &line(2, &ids[3])
            + &line(3, "");
        let r = parse(&raw);
        assert_eq!(r.len(), 4);
        assert_eq!(r[0]["routes"], json!([0, 1]));
        assert_eq!(r[1]["pass"], json!([1]));
        assert_eq!(r[2]["routes"], json!([0]));
        assert_eq!(r[3]["label"], "subject\tα");
    }
    #[test]
    fn conflicts_are_never_untracked_or_automatically_staged() {
        let s = status("UU index.php\0AA new\0DD old\0?? image.png\0MM foo\0");
        assert_eq!(s.conflicts.len(), 3);
        assert_eq!(s.staged.len(), 1);
        assert_eq!(s.changed.len(), 2);
    }
}
