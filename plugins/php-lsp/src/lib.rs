use trorpad_plugin::{Plugin, Value, host, json};

const PANEL: &str = "php";
const EXTENSIONS: [&str; 7] = ["php", "php3", "php4", "php5", "php7", "php8", "phtml"];

#[derive(Default)]
struct Php;

trorpad_plugin::export!(Php);

fn supports(path: &str) -> bool {
    path.split_once(": ").is_some_and(|(_, path)| {
        path.starts_with('/')
            && path
                .rsplit_once('.')
                .is_some_and(|(_, ext)| EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)))
    })
}
fn profile(page: &str) -> Result<Value, String> {
    if !matches!(
        page,
        "resume" | "diagnostics" | "complete" | "define" | "settings"
    ) {
        return Err("Unknown PHP view".into());
    }
    Ok(
        json!({"server":"intelephense","extensions":EXTENSIONS,"triggers":["->","?->","::"],"page":page}),
    )
}
fn view(page: &str, show: bool) -> Result<(), String> {
    if host::api() < 13 {
        return Err("Обновите TrorPad до 0.69.0 / Update TrorPad to 0.69.0".into());
    }
    let config = profile(page)?;
    if show {
        host::show_panel(PANEL)?
    }
    host::language(PANEL, config)
}
impl Plugin for Php {
    fn command(&mut self, id: &str) -> Result<(), String> {
        view(id, true)
    }
    fn event(&mut self, name: &str, params: &Value) -> Result<(), String> {
        match name {
            "gutter" if params["key"] == "lsp" => view("diagnostics", true),
            "status" => view("settings", true),
            "activeChanged" => {
                let active = params["path"].as_str().is_some_and(supports);
                host::status(if active { "PHP · LSP" } else { "" }, "Intelephense · SSH")
            }
            _ => Ok(()),
        }
    }
    fn panel_open(&mut self, panel: &str) -> Result<(), String> {
        if panel == PANEL {
            view("resume", false)
        } else {
            Ok(())
        }
    }
    fn panel_event(&mut self, panel: &str, id: &str, _: &Value) -> Result<(), String> {
        if panel == PANEL {
            view(id, false)
        } else {
            Ok(())
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_remote_documents() {
        assert!(supports("прод: /папка/INDEX.PHP"));
        assert!(supports("dev: /views/template.phtml"));
        for path in [
            "/local/file.php",
            "D:\\file.php",
            "dev: /index.html",
            "dev: /index.php.bak",
        ] {
            assert!(!supports(path))
        }
    }
    #[test]
    fn commands_do_not_accept_shell_strings() {
        assert_eq!(profile("complete").unwrap()["triggers"][2], "::");
        assert!(profile("exec").is_err());
        assert!(profile("allow").is_err());
    }
}
