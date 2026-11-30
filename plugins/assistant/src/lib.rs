use trorpad_plugin::{Plugin, Value, host, json, ui};

const LIMIT: usize = 150_000;
const KEPT: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Provider {
    #[default]
    Anthropic,
    OpenAi,
    Ollama,
    Other,
}

pub const PROVIDERS: [Provider; 4] = [
    Provider::Anthropic,
    Provider::OpenAi,
    Provider::Ollama,
    Provider::Other,
];

impl Provider {
    pub fn name(self) -> &'static str {
        match self {
            Provider::Anthropic => "Anthropic",
            Provider::OpenAi => "OpenAI",
            Provider::Ollama => "Ollama",
            Provider::Other => "Другой сервис",
        }
    }

    pub fn from_name(name: &str) -> Self {
        PROVIDERS
            .into_iter()
            .find(|p| p.name() == name)
            .unwrap_or_default()
    }

    fn secret(self) -> Option<&'static str> {
        match self {
            Provider::Anthropic => Some("anthropic_key"),
            Provider::OpenAi => Some("openai_key"),
            Provider::Ollama => None,
            Provider::Other => Some("other_key"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Service {
    pub provider: Provider,
    pub base: String,
    pub keyed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub user: bool,
    pub content: String,
    pub shown: String,
    pub note: String,
}

#[derive(Debug, PartialEq)]
pub struct Request {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct Reply {
    pub text: String,
    pub used: Option<(u64, u64)>,
}

#[derive(Debug, PartialEq)]
pub enum Part {
    Text(String),
    Code(String, String),
}

fn headers(service: &Service) -> Vec<(&'static str, String)> {
    let secret = service.provider.secret().filter(|_| service.keyed);
    match (service.provider, secret) {
        (Provider::Anthropic, secret) => vec![
            (
                "x-api-key",
                format!("{{secret:{}}}", secret.unwrap_or("anthropic_key")),
            ),
            ("anthropic-version", "2023-06-01".into()),
            ("content-type", "application/json".into()),
        ],
        (_, Some(secret)) => vec![
            ("authorization", format!("Bearer {{secret:{secret}}}")),
            ("content-type", "application/json".into()),
        ],
        (_, None) => vec![("content-type", "application/json".into())],
    }
}

pub fn models_request(service: &Service) -> Request {
    Request {
        url: format!("{}/models", service.base),
        headers: headers(service),
        body: None,
    }
}

pub fn chat_request(
    service: &Service,
    model: &str,
    system: &str,
    history: &[Message],
    limit: u64,
) -> Request {
    let turns: Vec<Value> = history
        .iter()
        .map(|m| json!({"role": if m.user { "user" } else { "assistant" }, "content": m.content}))
        .collect();
    let body = match service.provider {
        Provider::Anthropic => json!({
            "model": model,
            "max_tokens": limit,
            "system": system,
            "messages": turns,
        }),
        provider => {
            let mut messages = vec![json!({"role": "system", "content": system})];
            messages.extend(turns);
            let mut body = json!({"model": model, "messages": messages, "stream": false});
            let field = if provider == Provider::OpenAi {
                "max_completion_tokens"
            } else {
                "max_tokens"
            };
            body[field] = json!(limit);
            body
        }
    };
    let path = match service.provider {
        Provider::Anthropic => "messages",
        _ => "chat/completions",
    };
    Request {
        url: format!("{}/{path}", service.base),
        headers: headers(service),
        body: Some(body.to_string()),
    }
}

fn problem(status: u16, body: &str) -> String {
    let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let message = parsed["error"]["message"]
        .as_str()
        .or(parsed["error"].as_str())
        .or(parsed["message"].as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| body.chars().take(300).collect());
    match status {
        401 | 403 => format!(
            "Сервис не принял ключ API ({status}). Проверьте ключ в настройках плагина. {message}"
        ),
        404 => format!("Не найдено (404): проверьте адрес сервиса и название модели. {message}"),
        429 => format!("Слишком много запросов или закончились средства на счёте (429). {message}"),
        _ => format!("Ошибка сервиса ({status}): {message}"),
    }
}

pub fn parse_chat(provider: Provider, status: u16, body: &str) -> Result<Reply, String> {
    if status != 200 {
        return Err(problem(status, body));
    }
    let parsed: Value =
        serde_json::from_str(body).map_err(|e| format!("Непонятный ответ сервиса: {e}"))?;
    let (text, used) = match provider {
        Provider::Anthropic => (
            parsed["content"]
                .as_array()
                .map(|blocks| {
                    blocks
                        .iter()
                        .filter_map(|b| b["text"].as_str())
                        .collect::<Vec<_>>()
                        .join("")
                })
                .unwrap_or_default(),
            parsed["usage"]["input_tokens"]
                .as_u64()
                .zip(parsed["usage"]["output_tokens"].as_u64()),
        ),
        _ => (
            parsed["choices"][0]["message"]["content"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            parsed["usage"]["prompt_tokens"]
                .as_u64()
                .zip(parsed["usage"]["completion_tokens"].as_u64()),
        ),
    };
    if text.trim().is_empty() {
        return Err("Сервис вернул пустой ответ.".into());
    }
    Ok(Reply { text, used })
}

pub fn parse_models(provider: Provider, status: u16, body: &str) -> Result<Vec<String>, String> {
    if status != 200 {
        return Err(problem(status, body));
    }
    let parsed: Value =
        serde_json::from_str(body).map_err(|e| format!("Непонятный ответ сервиса: {e}"))?;
    let mut ids: Vec<String> = parsed["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| m["id"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if provider == Provider::OpenAi {
        let skip = [
            "audio",
            "realtime",
            "tts",
            "transcribe",
            "image",
            "embedding",
            "search",
            "moderation",
            "instruct",
            "dall-e",
            "whisper",
        ];
        ids.retain(|id| {
            let chat = id.starts_with("gpt-")
                || id.starts_with("chatgpt")
                || (id.starts_with('o') && id[1..].starts_with(|c: char| c.is_ascii_digit()));
            chat && !skip.iter().any(|s| id.contains(s))
        });
        ids.sort_by(|a, b| (!a.starts_with("gpt-"), b).cmp(&(!b.starts_with("gpt-"), a)));
    }
    Ok(ids)
}

pub fn preferred(provider: Provider, models: &[String]) -> String {
    let hint = match provider {
        Provider::Anthropic => "sonnet",
        _ => "",
    };
    models
        .iter()
        .find(|m| !hint.is_empty() && m.contains(hint))
        .or(models.first())
        .cloned()
        .unwrap_or_default()
}

pub fn parts(text: &str) -> Vec<Part> {
    let mut out = Vec::new();
    let mut prose = String::new();
    let mut code: Option<(String, String)> = None;
    for line in text.split_inclusive('\n') {
        let fence = line.trim_start().starts_with("```");
        match (&mut code, fence) {
            (None, true) => {
                if !prose.trim().is_empty() {
                    out.push(Part::Text(prose.trim().to_owned()));
                }
                prose.clear();
                let lang = line.trim().trim_start_matches('`').trim().to_owned();
                code = Some((lang, String::new()));
            }
            (Some(_), true) => {
                if let Some((lang, body)) = code.take() {
                    out.push(Part::Code(lang, body.trim_end_matches('\n').to_owned()));
                }
            }
            (Some((_, body)), false) => body.push_str(line),
            (None, false) => prose.push_str(line),
        }
    }
    if let Some((lang, body)) = code {
        out.push(Part::Code(lang, body.trim_end_matches('\n').to_owned()));
    }
    if !prose.trim().is_empty() {
        out.push(Part::Text(prose.trim().to_owned()));
    }
    out
}

pub fn extension(lang: &str) -> &str {
    match lang.to_ascii_lowercase().as_str() {
        "rust" | "rs" => "rs",
        "python" | "py" => "py",
        "javascript" | "js" => "js",
        "typescript" | "ts" => "ts",
        "php" => "php",
        "html" => "html",
        "css" => "css",
        "scss" => "scss",
        "json" => "json",
        "sql" => "sql",
        "bash" | "sh" | "shell" => "sh",
        "go" => "go",
        "java" => "java",
        "c" => "c",
        "cpp" | "c++" => "cpp",
        "csharp" | "c#" | "cs" => "cs",
        "xml" => "xml",
        "yaml" | "yml" => "yml",
        "twig" => "twig",
        "markdown" | "md" => "md",
        _ => "txt",
    }
}

const SYSTEM: &str = "Ты помощник программиста в редакторе кода TrorPad. Отвечай на языке вопроса, коротко и по делу. Код всегда давай в блоках ``` с названием языка; если исправляешь фрагмент, давай его целиком, чтобы им можно было заменить исходный.";

fn quick(id: &str) -> Option<&'static str> {
    match id {
        "explain" => Some("Объясни, что делает этот код."),
        "review" => Some(
            "Найди ошибки и слабые места в этом коде. Для каждой скажи, где она и как исправить.",
        ),
        "improve" => Some(
            "Улучши этот код: читаемость, надёжность, скорость. Дай исправленный вариант целиком одним блоком кода и коротко перечисли изменения.",
        ),
        _ => None,
    }
}

#[derive(Default)]
pub struct Assistant {
    loaded: bool,
    provider: Provider,
    model: String,
    models: Vec<String>,
    draft: String,
    file: bool,
    selection: bool,
    chat: Vec<Message>,
    pending: Option<String>,
    error: String,
}

impl Assistant {
    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let state: Value = host::storage_get("state")
            .ok()
            .flatten()
            .unwrap_or(Value::Null);
        self.provider = Provider::from_name(state["provider"].as_str().unwrap_or_default());
        self.model = state["model"].as_str().unwrap_or_default().to_owned();
        self.models = state["models"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        self.file = state["file"].as_bool().unwrap_or(false);
        self.selection = state["selection"].as_bool().unwrap_or(true);
        self.chat = state["chat"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|m| Message {
                        user: m["user"].as_bool().unwrap_or(false),
                        content: m["content"].as_str().unwrap_or_default().to_owned(),
                        shown: m["shown"].as_str().unwrap_or_default().to_owned(),
                        note: m["note"].as_str().unwrap_or_default().to_owned(),
                    })
                    .collect()
            })
            .unwrap_or_default();
    }

    fn save(&self) {
        let chat: Vec<Value> = self
            .chat
            .iter()
            .map(
                |m| json!({"user": m.user, "content": m.content, "shown": m.shown, "note": m.note}),
            )
            .collect();
        let _ = host::storage_set(
            "state",
            &json!({
                "provider": self.provider.name(),
                "model": self.model,
                "models": self.models,
                "file": self.file,
                "selection": self.selection,
                "chat": chat,
            }),
        );
    }

    fn service(&self) -> Result<Service, String> {
        let keyed = self
            .provider
            .secret()
            .is_some_and(|key| host::setting::<bool>(key).unwrap_or(false));
        let setting = |key: &str| {
            host::setting::<String>(key)
                .unwrap_or_default()
                .trim()
                .trim_end_matches('/')
                .to_owned()
        };
        let base = match self.provider {
            Provider::Anthropic => "https://api.anthropic.com/v1".to_owned(),
            Provider::OpenAi => "https://api.openai.com/v1".to_owned(),
            Provider::Ollama => {
                let url = setting("ollama_url");
                let url = if url.is_empty() {
                    "http://localhost:11434".to_owned()
                } else {
                    url
                };
                format!("{}/v1", url.trim_end_matches("/v1"))
            }
            Provider::Other => setting("other_url"),
        };
        if base.is_empty() {
            return Err(
                "Укажите адрес сервиса в настройках плагина (Плагины → ИИ-ассистент → Настройки…)."
                    .into(),
            );
        }
        if !keyed && matches!(self.provider, Provider::Anthropic | Provider::OpenAi) {
            return Err(format!(
                "Введите ключ API {} в настройках плагина (Плагины → ИИ-ассистент → Настройки…).",
                self.provider.name()
            ));
        }
        Ok(Service {
            provider: self.provider,
            base,
            keyed,
        })
    }

    fn fetch_models(&mut self) -> Result<(), String> {
        let service = self.service()?;
        let request = models_request(&service);
        let headers: Vec<(&str, &str)> = request
            .headers
            .iter()
            .map(|(k, v)| (*k, v.as_str()))
            .collect();
        host::because("Список моделей");
        let response = host::http_timeout("GET", &request.url, &headers, None, 30)?;
        self.models = parse_models(service.provider, response.status, &response.body)?;
        if !self.models.contains(&self.model) {
            self.model = preferred(service.provider, &self.models);
        }
        self.save();
        Ok(())
    }

    fn context(&self, file: bool, selection: bool) -> Result<(String, String), String> {
        let mut extra = String::new();
        let mut notes = Vec::new();
        if !(file || selection) {
            return Ok((extra, String::new()));
        }
        let info = host::info()?;
        let name = info
            .path
            .as_deref()
            .map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p).to_owned())
            .unwrap_or_else(|| "без имени".into());
        let lang = info.syntax.to_ascii_lowercase();
        let fence = |text: &str| {
            let cut: String = text.chars().take(LIMIT).collect();
            let tail = if cut.len() < text.len() {
                "\n… (обрезано)"
            } else {
                ""
            };
            format!("```{lang}\n{cut}{tail}\n```")
        };
        if file {
            let text = host::text()?;
            extra.push_str(&format!(
                "\n\nФайл {name} ({}):\n{}",
                info.syntax,
                fence(&text)
            ));
            notes.push(format!("файл {name}"));
        }
        if selection {
            let text = host::selected_text()?;
            if !text.is_empty() {
                extra.push_str(&format!(
                    "\n\nВыделенный фрагмент из {name}:\n{}",
                    fence(&text)
                ));
                notes.push("выделение".to_owned());
            }
        }
        let note = if notes.is_empty() {
            String::new()
        } else {
            format!("Приложено: {}", notes.join(", "))
        };
        Ok((extra, note))
    }

    fn ask(&mut self, question: &str, file: bool, selection: bool) -> Result<(), String> {
        let question = question.trim();
        if question.is_empty() {
            return Err("Напишите вопрос в поле выше.".into());
        }
        let (extra, note) = self.context(file, selection)?;
        let service = self.service()?;
        if self.model.is_empty() {
            self.fetch_models()?;
        }
        if self.model.is_empty() {
            return Err("Выберите модель: нажмите «Модели» и выберите из списка.".into());
        }
        self.chat.push(Message {
            user: true,
            content: format!("{question}{extra}"),
            shown: question.to_owned(),
            note,
        });
        let start = self.chat.len().saturating_sub(KEPT);
        let start = if self.chat[start].user {
            start
        } else {
            start + 1
        };
        self.pending = Some(question.to_owned());
        self.draft.clear();
        self.show()?;
        let mut system = SYSTEM.to_owned();
        let instructions = host::setting::<String>("instructions").unwrap_or_default();
        if !instructions.trim().is_empty() {
            system.push_str("\n\n");
            system.push_str(instructions.trim());
        }
        let limit = host::setting::<f64>("max_tokens")
            .unwrap_or(8000.0)
            .clamp(256.0, 200_000.0) as u64;
        let request = chat_request(&service, &self.model, &system, &self.chat[start..], limit);
        let headers: Vec<(&str, &str)> = request
            .headers
            .iter()
            .map(|(k, v)| (*k, v.as_str()))
            .collect();
        let outcome =
            host::http_timeout("POST", &request.url, &headers, request.body.as_deref(), 600)
                .and_then(|r| parse_chat(service.provider, r.status, &r.body));
        self.pending = None;
        match outcome {
            Ok(reply) => {
                let note = match reply.used {
                    Some((input, output)) => {
                        format!("{} · токенов: {input} + {output}", self.model)
                    }
                    None => self.model.clone(),
                };
                self.chat.push(Message {
                    user: false,
                    content: reply.text.clone(),
                    shown: reply.text,
                    note,
                });
            }
            Err(e) => {
                if let Some(asked) = self.chat.pop() {
                    self.draft = asked.shown;
                }
                self.error = e;
            }
        }
        self.save();
        Ok(())
    }

    fn code(&self, id: &str) -> Option<(String, String)> {
        let mut fields = id.split(':').skip(1);
        let message: usize = fields.next()?.parse().ok()?;
        let part: usize = fields.next()?.parse().ok()?;
        match parts(&self.chat.get(message)?.shown)
            .into_iter()
            .nth(part)?
        {
            Part::Code(lang, code) => Some((lang, code)),
            Part::Text(_) => None,
        }
    }

    fn show(&self) -> Result<(), String> {
        let names: Vec<&str> = PROVIDERS.iter().map(|p| p.name()).collect();
        let mut models = self.models.clone();
        if !self.model.is_empty() && !models.contains(&self.model) {
            models.insert(0, self.model.clone());
        }
        let mut items = vec![
            ui::row(vec![
                ui::select("provider", self.provider.name(), &names),
                if models.is_empty() {
                    ui::input("model_name", &self.model, "модель")
                } else {
                    ui::select("model", &self.model, &models)
                },
                ui::button("models", "Модели"),
            ]),
            ui::multiline("draft", &self.draft),
            ui::row(vec![
                ui::checkbox("file", "Текущий файл", self.file),
                ui::checkbox("selection", "Выделение", self.selection),
            ]),
            ui::row(vec![
                ui::primary("send", "Отправить"),
                ui::button("explain", "Объяснить"),
                ui::button("review", "Найти ошибки"),
                ui::button("improve", "Улучшить"),
                ui::button("new", "Новый разговор"),
            ]),
        ];
        if !self.error.is_empty() {
            items.push(ui::text(&self.error));
        }
        if let Some(question) = &self.pending {
            items.push(ui::separator());
            items.push(ui::small("Вы"));
            items.push(ui::text(question));
            items.push(ui::strong("Думаю…"));
        }
        let shown = self.chat.len() - usize::from(self.pending.is_some());
        let turns: Vec<(usize, &Message)> = self.chat[..shown].iter().enumerate().collect();
        for pair in turns.rchunks(2) {
            items.push(ui::separator());
            for (index, message) in pair {
                items.push(ui::small(if message.user {
                    "Вы"
                } else {
                    "Ассистент"
                }));
                if message.user {
                    items.push(ui::text(&message.shown));
                } else {
                    for (n, part) in parts(&message.shown).into_iter().enumerate() {
                        match part {
                            Part::Text(text) => items.push(ui::text(&text)),
                            Part::Code(_, code) => {
                                items.push(ui::code(&code));
                                items.push(ui::row(vec![
                                    ui::button(&format!("ins:{index}:{n}"), "В редактор"),
                                    ui::button(&format!("tab:{index}:{n}"), "Во вкладку"),
                                ]));
                            }
                        }
                    }
                }
                if !message.note.is_empty() {
                    items.push(ui::small(&message.note));
                }
            }
        }
        if self.chat.is_empty() && self.pending.is_none() {
            items.push(ui::space(8.0));
            items.push(ui::small(
                "Задайте вопрос о коде. Галочки добавляют к вопросу текущий файл или выделенный фрагмент. Ключи API и адреса сервисов — в «Плагины → ИИ-ассистент → Настройки…». Оплата запросов — у выбранного сервиса.",
            ));
        }
        host::panel("chat", ui::column(items))
    }
}

impl Plugin for Assistant {
    fn command(&mut self, id: &str) -> Result<(), String> {
        self.load();
        self.error.clear();
        host::show_panel("chat")?;
        if let Some(prompt) = quick(id) {
            if host::selected_text()?.trim().is_empty() {
                host::notify("Сначала выделите код")?;
                return self.show();
            }
            if let Err(e) = self.ask(prompt, false, true) {
                self.error = e;
            }
        }
        self.show()
    }

    fn panel_open(&mut self, _panel: &str) -> Result<(), String> {
        self.load();
        if self.models.is_empty() && self.service().is_ok() {
            let _ = self.fetch_models();
        }
        self.show()
    }

    fn panel_event(&mut self, _panel: &str, id: &str, value: &Value) -> Result<(), String> {
        self.load();
        let text = value.as_str().unwrap_or_default().to_owned();
        match id {
            "draft" => {
                self.draft = text;
                return Ok(());
            }
            "model_name" => {
                self.model = text.trim().to_owned();
                self.save();
                return Ok(());
            }
            _ => {}
        }
        self.error.clear();
        let result = match id {
            "provider" => {
                self.provider = Provider::from_name(&text);
                self.models.clear();
                self.model.clear();
                self.save();
                if self.service().is_ok() {
                    self.fetch_models()
                } else {
                    Ok(())
                }
            }
            "model" => {
                self.model = text;
                self.save();
                Ok(())
            }
            "models" => self.fetch_models(),
            "file" => {
                self.file = value.as_bool().unwrap_or(false);
                self.save();
                Ok(())
            }
            "selection" => {
                self.selection = value.as_bool().unwrap_or(false);
                self.save();
                Ok(())
            }
            "send" => {
                let draft = self.draft.clone();
                self.ask(&draft, self.file, self.selection)
            }
            "explain" | "review" | "improve" => match host::selected_text() {
                Ok(text) if !text.trim().is_empty() => {
                    self.ask(quick(id).unwrap_or_default(), false, true)
                }
                Ok(_) => Err("Сначала выделите код в редакторе.".into()),
                Err(e) => Err(e),
            },
            "new" => {
                self.chat.clear();
                self.save();
                Ok(())
            }
            other if other.starts_with("ins:") => match self.code(other) {
                Some((_, code)) => host::replace_selection(&code),
                None => Ok(()),
            },
            other if other.starts_with("tab:") => match self.code(other) {
                Some((lang, code)) => host::open_tab(&format!("ответ.{}", extension(&lang)), &code),
                None => Ok(()),
            },
            _ => Ok(()),
        };
        if let Err(e) = result {
            self.error = e;
        }
        self.show()
    }
}

trorpad_plugin::export!(Assistant);

#[cfg(test)]
mod tests {
    use super::*;

    fn service(provider: Provider, keyed: bool) -> Service {
        Service {
            provider,
            base: "https://example.test/v1".into(),
            keyed,
        }
    }

    fn history() -> Vec<Message> {
        vec![Message {
            user: true,
            content: "hi".into(),
            shown: "hi".into(),
            note: String::new(),
        }]
    }

    #[test]
    fn anthropic_request_has_its_own_shape() {
        let request = chat_request(
            &service(Provider::Anthropic, true),
            "claude-x",
            "sys",
            &history(),
            1000,
        );
        assert_eq!(request.url, "https://example.test/v1/messages");
        assert!(
            request
                .headers
                .contains(&("x-api-key", "{secret:anthropic_key}".into()))
        );
        let body: Value = serde_json::from_str(request.body.as_deref().unwrap()).unwrap();
        assert_eq!(body["system"], "sys");
        assert_eq!(body["max_tokens"], 1000);
        assert_eq!(body["messages"][0]["role"], "user");
    }

    #[test]
    fn openai_compatible_requests() {
        let openai = chat_request(
            &service(Provider::OpenAi, true),
            "gpt-x",
            "sys",
            &history(),
            500,
        );
        assert_eq!(openai.url, "https://example.test/v1/chat/completions");
        assert!(
            openai
                .headers
                .contains(&("authorization", "Bearer {secret:openai_key}".into()))
        );
        let body: Value = serde_json::from_str(openai.body.as_deref().unwrap()).unwrap();
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][1]["content"], "hi");
        assert_eq!(body["max_completion_tokens"], 500);
        let local = chat_request(
            &service(Provider::Ollama, false),
            "qwen",
            "sys",
            &history(),
            500,
        );
        assert!(!local.headers.iter().any(|(k, _)| *k == "authorization"));
        let body: Value = serde_json::from_str(local.body.as_deref().unwrap()).unwrap();
        assert_eq!(body["max_tokens"], 500);
        let other = chat_request(
            &service(Provider::Other, false),
            "deepseek-chat",
            "sys",
            &history(),
            500,
        );
        assert!(!other.headers.iter().any(|(k, _)| *k == "authorization"));
        let keyed = models_request(&service(Provider::Other, true));
        assert_eq!(keyed.url, "https://example.test/v1/models");
        assert!(
            keyed
                .headers
                .contains(&("authorization", "Bearer {secret:other_key}".into()))
        );
    }

    #[test]
    fn replies_and_errors_are_read() {
        let claude = r#"{"content":[{"type":"text","text":"Hello"}],"usage":{"input_tokens":12,"output_tokens":3}}"#;
        assert_eq!(
            parse_chat(Provider::Anthropic, 200, claude).unwrap(),
            Reply {
                text: "Hello".into(),
                used: Some((12, 3))
            }
        );
        let openai = r#"{"choices":[{"message":{"role":"assistant","content":"Hi"}}],"usage":{"prompt_tokens":5,"completion_tokens":1}}"#;
        assert_eq!(
            parse_chat(Provider::Other, 200, openai).unwrap(),
            Reply {
                text: "Hi".into(),
                used: Some((5, 1))
            }
        );
        let denied = parse_chat(
            Provider::OpenAi,
            401,
            r#"{"error":{"message":"Incorrect API key"}}"#,
        )
        .unwrap_err();
        assert!(
            denied.contains("ключ") && denied.contains("Incorrect API key"),
            "{denied}"
        );
        assert!(parse_chat(Provider::Ollama, 200, r#"{"choices":[]}"#).is_err());
    }

    #[test]
    fn model_lists() {
        let openai = r#"{"data":[{"id":"whisper-1"},{"id":"gpt-4o"},{"id":"o3-mini"},{"id":"gpt-5"},{"id":"text-embedding-3-small"},{"id":"gpt-4o-audio-preview"},{"id":"omni-moderation-latest"}]}"#;
        assert_eq!(
            parse_models(Provider::OpenAi, 200, openai).unwrap(),
            ["gpt-5", "gpt-4o", "o3-mini"]
        );
        let claude = r#"{"data":[{"id":"claude-opus-5-5"},{"id":"claude-sonnet-5-5"}]}"#;
        let list = parse_models(Provider::Anthropic, 200, claude).unwrap();
        assert_eq!(preferred(Provider::Anthropic, &list), "claude-sonnet-5-5");
        assert_eq!(
            preferred(Provider::Ollama, &["qwen3:8b".into()]),
            "qwen3:8b"
        );
        assert_eq!(preferred(Provider::Ollama, &[]), "");
    }

    #[test]
    fn code_blocks_are_split_out() {
        let text = "Вот так:\n```php\necho 1;\n```\nИ ещё\n```\nplain\n";
        assert_eq!(
            parts(text),
            vec![
                Part::Text("Вот так:".into()),
                Part::Code("php".into(), "echo 1;".into()),
                Part::Text("И ещё".into()),
                Part::Code(String::new(), "plain".into()),
            ]
        );
        assert_eq!(extension("PHP"), "php");
        assert_eq!(extension(""), "txt");
    }
}
