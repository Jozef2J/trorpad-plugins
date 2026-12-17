use super::*;

pub(super) fn section(panel: &str) -> Option<&str> {
    panel.strip_prefix("git-").filter(|tab| {
        matches!(
            *tab,
            "files" | "changes" | "graph" | "branches" | "pulls" | "issues" | "runs"
        )
    })
}

impl Panel {
    pub(super) fn showing(&self, tab: &str) -> bool {
        self.tab == tab || self.home.as_deref() == Some(tab) || self.panels.contains(tab)
    }

    pub(super) fn closed_for(&self, tab: &str) -> bool {
        if self.tab == tab {
            self.closed
        } else {
            self.pages.get(tab).is_some_and(|p| p.0)
        }
    }

    pub(super) fn card_for(&self, tab: &str) -> &str {
        if self.tab == tab {
            &self.card
        } else {
            self.pages.get(tab).map_or("", |p| &p.1)
        }
    }

    pub(super) fn switch_to(&mut self, tab: &str) {
        if self.tab == tab {
            return;
        }
        let old = std::mem::replace(&mut self.tab, tab.into());
        self.pages
            .insert(old, (self.closed, std::mem::take(&mut self.card)));
        (self.closed, self.card) = self.pages.remove(tab).unwrap_or_default();
    }

    pub(super) fn in_section(
        &mut self,
        tab: Option<&str>,
        f: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        let Some(tab) = tab else { return f(self) };
        self.home = Some(self.tab.clone());
        self.switch_to(tab);
        let result = f(self);
        if let Some(home) = self.home.take() {
            self.switch_to(&home);
        }
        result
    }

    pub(super) fn open_panel(&mut self, panel: &str) -> Result<(), String> {
        let section = section(panel);
        if let Some(tab) = section {
            self.panels.insert(tab.into());
        }
        let changed = !self.open || self.root != host::info()?.root.unwrap_or_default();
        self.open = true;
        self.notice.clear();
        if changed || (section.is_none() && self.screen != Screen::Remote) {
            self.start();
            self.show()?;
            self.enter();
        }
        if let Some(tab) = section
            && matches!(self.screen, Screen::Repo | Screen::Remote)
            && (self.screen == Screen::Remote
                || !matches!(tab, "runs" | "issues" | "pulls")
                || self.tabs_shown())
            && !changed
        {
            if let Err(e) = self.in_section(Some(tab), |this| this.select_tab(tab)) {
                self.notice = e;
            }
            self.busy.clear();
        }
        self.show()
    }

    pub(super) fn reload_pinned(&mut self) -> Result<(), String> {
        for tab in self.panels.clone() {
            if matches!(tab.as_str(), "graph" | "pulls" | "issues" | "runs")
                && let Err(e) = self.in_section(Some(&tab), |this| this.select_tab(&tab))
            {
                self.notice = e;
            }
        }
        Ok(())
    }

    fn panel_spec(&self, panel: &str) -> Value {
        let mut spec = self.spec();
        let owner = if self.workflow_panel.is_empty() {
            "git"
        } else {
            &self.workflow_panel
        };
        if owner != panel
            && let Some(obj) = spec.as_object_mut()
        {
            obj.remove("plan");
            obj.remove("conflict");
        }
        spec
    }

    fn pinned_spec(&self) -> Value {
        let mut spec = if matches!(self.screen, Screen::Repo | Screen::Remote) {
            self.panel_spec(&format!("git-{}", self.tab))
        } else {
            Value::Null
        };
        let available = spec["tabs"]
            .as_array()
            .is_some_and(|tabs| tabs.iter().any(|t| t["id"] == self.tab));
        if !available {
            spec = ui::column(vec![
                ui::text("Выберите репозиторий с доступом к этому разделу."),
                ui::button("open_git", "Открыть Git"),
            ]);
        }
        spec["pinned"] = json!(true);
        spec
    }

    pub(super) fn publish_panels(&mut self) -> Result<(), String> {
        let active = self.tab.clone();
        if let Some(home) = self.home.clone() {
            self.switch_to(&home);
        }
        let main = self.panel_spec("git");
        let mut result = host::panel("git", main);
        for tab in self.panels.clone() {
            if result.is_err() {
                break;
            }
            self.switch_to(&tab);
            result = host::panel(&format!("git-{tab}"), self.pinned_spec());
        }
        self.switch_to(&active);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_covers_all_tabs_and_pins_route_independently() {
        let manifest: Value = serde_json::from_str(include_str!("../../plugin.json")).unwrap();
        let mut panel = Panel {
            screen: Screen::Remote,
            edit: Some(Edit::default()),
            tab: "files".into(),
            ..Default::default()
        };
        let spec = panel.remote_spec();
        assert_eq!(spec["tabs"].as_array().unwrap().len(), 7);
        for item in spec["tabs"].as_array().unwrap() {
            let id = item["panel"].as_str().unwrap();
            assert!(
                manifest["panels"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|p| p["id"] == id)
            );
            panel
                .in_section(section(id), |p| {
                    let view = p.pinned_spec();
                    assert_eq!(view["tab"], item["id"]);
                    assert_eq!(view["pinned"], true);
                    assert_eq!(view["root"], spec["root"]);
                    Ok(())
                })
                .unwrap();
            assert_eq!(panel.tab, "files");
        }
        assert!(section("git-unknown").is_none());
    }

    #[test]
    fn pinned_filters_survive_switching_sections_and_errors() {
        let mut p = Panel {
            tab: "changes".into(),
            ..Default::default()
        };
        let failed = p.in_section(Some("pulls"), |p| {
            p.closed = true;
            p.card = "34".into();
            Err("offline".into())
        });
        assert!(failed.is_err());
        assert_eq!(p.tab, "changes");
        p.switch_to("issues");
        p.card = "19".into();
        assert!(p.closed_for("pulls"));
        assert!(!p.closed_for("issues"));
        assert_eq!(p.card_for("pulls"), "34");
        p.reset_browser("files");
        assert!(!p.closed_for("pulls"));
        assert_eq!(p.card_for("issues"), "");
    }
}
