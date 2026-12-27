use trorpad_plugin::{Plugin, Value, host, json};

const PANEL: &str = "php";
const EXTENSIONS: [&str; 22] = [
    "php", "php3", "php4", "php5", "php7", "php8", "phtml", "py", "pyi", "js", "ts", "jsx", "tsx",
    "mjs", "cjs", "html", "htm", "css", "less", "scss", "json", "jsonc",
];

#[derive(Default)]
struct Code;

trorpad_plugin::export!(Code);

fn supports(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}
fn profile(page: &str) -> Result<Value, String> {
    if !matches!(
        page,
        "resume" | "diagnostics" | "complete" | "define" | "settings"
    ) {
        return Err("Unknown language view".into());
    }
    Ok(
        json!({"server":"local","extensions":EXTENSIONS,"triggers":["->","?->","::",".","<",":"],"page":page}),
    )
}
fn view(page: &str, show: bool) -> Result<(), String> {
    if host::api() < 14 {
        return Err("Обновите TrorPad до 0.70.0 / Update TrorPad to 0.70.0".into());
    }
    let config = profile(page)?;
    if show {
        host::show_panel(PANEL)?
    }
    host::language(PANEL, config)
}
impl Plugin for Code {
    fn command(&mut self, id: &str) -> Result<(), String> {
        view(id, true)
    }
    fn event(&mut self, name: &str, params: &Value) -> Result<(), String> {
        match name {
            "gutter" if params["key"] == "lsp" => view("diagnostics", true),
            "status" => view("settings", true),
            "activeChanged" => {
                let active = params["path"].as_str().is_some_and(supports);
                host::status(if active { "Code Intelligence" } else { "" }, "Local")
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
    fn filters_supported_documents() {
        assert!(supports("прод: /папка/INDEX.PHP"));
        assert!(supports("dev: /views/template.phtml"));
        assert!(supports("/local/file.php"));
        assert!(supports("D:\\file.php"));
        assert!(supports("dev: /index.html"));
        for path in ["dev: /file.exe", "dev: /index.php.bak"] {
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
