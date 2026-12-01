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

#[derive(Clone, Default)]
struct Chat {
    id: u64,
    title: String,
    messages: Vec<Message>,
}

#[derive(Default)]
pub struct Assistant {
    loaded: bool,
    api: u32,
    provider: Provider,
    model: String,
    models: Vec<(Provider, Vec<String>)>,
    file: bool,
    selection: bool,
    chats: Vec<Chat>,
    current: usize,
    counter: u64,
    busy: Option<String>,
    error: String,
}

fn message_json(m: &Message) -> Value {
    json!({"user": m.user, "content": m.content, "shown": m.shown, "note": m.note})
}

fn message_from(m: &Value) -> Message {
    Message {
        user: m["user"].as_bool().unwrap_or(false),
        content: m["content"].as_str().unwrap_or_default().to_owned(),
        shown: m["shown"].as_str().unwrap_or_default().to_owned(),
        note: m["note"].as_str().unwrap_or_default().to_owned(),
    }
}

fn short(text: &str, limit: usize) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    if line.chars().count() > limit {
        format!("{}…", line.chars().take(limit).collect::<String>())
    } else {
        line.to_owned()
    }
}

impl Assistant {
    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        self.api = trorpad_plugin::request("api", json!({}))
            .ok()
            .and_then(|v| v.as_u64())
            .unwrap_or(1) as u32;
        let state: Value = host::storage_get("state")
            .ok()
            .flatten()
            .unwrap_or(Value::Null);
        self.provider = Provider::from_name(state["provider"].as_str().unwrap_or_default());
        self.model = state["model"].as_str().unwrap_or_default().to_owned();
        self.file = state["file"].as_bool().unwrap_or(false);
        self.selection = state["selection"].as_bool().unwrap_or(true);
        self.counter = state["counter"].as_u64().unwrap_or(0);
        for provider in PROVIDERS {
            let list: Vec<String> = state["models"][provider.name()]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            self.models.push((provider, list));
        }
        if let Some(chats) = state["chats"].as_array() {
            self.chats = chats
                .iter()
                .map(|c| Chat {
                    id: c["id"].as_u64().unwrap_or(0),
                    title: c["title"].as_str().unwrap_or_default().to_owned(),
                    messages: c["messages"]
                        .as_array()
                        .map(|a| a.iter().map(message_from).collect())
                        .unwrap_or_default(),
                })
                .collect();
        } else if let Some(old) = state["chat"].as_array() {
            let messages: Vec<Message> = old.iter().map(message_from).collect();
            let title = messages
                .first()
                .map(|m| short(&m.shown, 40))
                .unwrap_or_default();
            self.chats.push(Chat {
                id: 0,
                title,
                messages,
            });
        }
        if self.chats.is_empty() {
            self.chats.push(Chat::default());
        }
        self.current = state["current"]
            .as_u64()
            .map(|c| c as usize)
            .unwrap_or(self.chats.len() - 1)
            .min(self.chats.len() - 1);
    }

    fn save(&self) {
        let chats: Vec<Value> = self
            .chats
            .iter()
            .filter(|c| !c.messages.is_empty())
            .map(|c| json!({"id": c.id, "title": c.title, "messages": c.messages.iter().map(message_json).collect::<Vec<_>>()}))
            .collect();
        let current = self
            .chats
            .iter()
            .filter(|c| !c.messages.is_empty())
            .position(|c| c.id == self.chats[self.current].id);
        let models: serde_json::Map<String, Value> = self
            .models
            .iter()
            .map(|(p, list)| (p.name().to_owned(), json!(list)))
            .collect();
        let _ = host::storage_set(
            "state",
            &json!({
                "provider": self.provider.name(),
                "model": self.model,
                "models": models,
                "file": self.file,
                "selection": self.selection,
                "counter": self.counter,
                "chats": chats,
                "current": current,
            }),
        );
    }

    fn chat(&mut self) -> &mut Chat {
        &mut self.chats[self.current]
    }

    fn models_of(&self, provider: Provider) -> &[String] {
        self.models
            .iter()
            .find(|(p, _)| *p == provider)
            .map(|(_, list)| list.as_slice())
            .unwrap_or_default()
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
            return Err("Укажите адрес сервиса: Плагины → ИИ-ассистент → Настройки…".into());
        }
        if !keyed && matches!(self.provider, Provider::Anthropic | Provider::OpenAi) {
            return Err(format!(
                "Нужен ключ API {}: Плагины → ИИ-ассистент → Настройки…",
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
        let list = parse_models(service.provider, response.status, &response.body)?;
        if !list.contains(&self.model) {
            self.model = preferred(service.provider, &list);
        }
        if let Some(slot) = self.models.iter_mut().find(|(p, _)| *p == service.provider) {
            slot.1 = list;
        }
        self.save();
        Ok(())
    }

    fn file_name(&self) -> Option<String> {
        let info = host::info().ok()?;
        let path = info.path?;
        Some(path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned())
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
            notes.push(name.clone());
        }
        if selection {
            let text = host::selected_text()?;
            if !text.is_empty() {
                extra.push_str(&format!(
                    "\n\nВыделенный фрагмент из {name}:\n{}",
                    fence(&text)
                ));
                notes.push(format!("выделение из {name}"));
            }
        }
        notes.dedup();
        Ok((extra, notes.join(" · ")))
    }

    fn ask(&mut self, question: &str, file: bool, selection: bool) -> Result<(), String> {
        let question = question.trim();
        if question.is_empty() {
            return Ok(());
        }
        let (extra, note) = self.context(file, selection)?;
        let service = self.service()?;
        if self.model.is_empty() {
            self.fetch_models()?;
        }
        if self.model.is_empty() {
            return Err("Выберите модель в списке под полем ввода.".into());
        }
        if self.chat().messages.is_empty() {
            self.chat().title = short(question, 40);
        }
        self.chat().messages.push(Message {
            user: true,
            content: format!("{question}{extra}"),
            shown: question.to_owned(),
            note,
        });
        let length = self.chat().messages.len();
        let start = length.saturating_sub(KEPT);
        let start = if self.chat().messages[start].user {
            start
        } else {
            start + 1
        };
        self.busy = Some("Думаю…".into());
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
        let history = self.chat().messages[start..].to_vec();
        let request = chat_request(&service, &self.model, &system, &history, limit);
        let headers: Vec<(&str, &str)> = request
            .headers
            .iter()
            .map(|(k, v)| (*k, v.as_str()))
            .collect();
        let outcome =
            host::http_timeout("POST", &request.url, &headers, request.body.as_deref(), 600)
                .and_then(|r| parse_chat(service.provider, r.status, &r.body));
        self.busy = None;
        match outcome {
            Ok(reply) => {
                let note = match reply.used {
                    Some((input, output)) => format!("{} · {input} → {output} токенов", self.model),
                    None => self.model.clone(),
                };
                self.chat().messages.push(Message {
                    user: false,
                    content: reply.text.clone(),
                    shown: reply.text,
                    note,
                });
            }
            Err(e) => {
                self.chat().messages.pop();
                self.error = e;
            }
        }
        self.save();
        Ok(())
    }

    fn options(&self) -> Vec<Value> {
        let mut out = Vec::new();
        for provider in PROVIDERS {
            let list = self.models_of(provider);
            if list.is_empty() {
                out.push(json!({"value": format!("{}|", provider.name()), "label": "Загрузить список моделей", "group": provider.name()}));
            }
            for model in list {
                out.push(json!({"value": format!("{}|{model}", provider.name()), "label": model, "group": provider.name()}));
            }
        }
        out
    }

    fn show(&self) -> Result<(), String> {
        if self.api < 4 {
            return host::panel(
                "chat",
                ui::column(vec![ui::text(
                    "Эта версия ИИ-ассистента работает в TrorPad 0.37 и новее. Обновите программу: Справка → Проверить обновления.",
                )]),
            );
        }
        let chat = &self.chats[self.current];
        let mut messages: Vec<Value> = chat
            .messages
            .iter()
            .enumerate()
            .map(|(i, m)| {
                json!({
                    "id": format!("{}-{i}", chat.id),
                    "role": if m.user { "user" } else { "assistant" },
                    "text": m.shown,
                    "note": m.note,
                })
            })
            .collect();
        if !self.error.is_empty() {
            messages.push(json!({"id": format!("err-{}-{}", chat.id, self.error.len() + chat.messages.len()), "role": "error", "text": self.error}));
        }
        let file = self.file_name();
        let mut chips = Vec::new();
        chips.push(json!({"id": "file", "label": file.clone().unwrap_or_else(|| "Текущий файл".into()), "icon": "file", "on": self.file}));
        chips.push(json!({"id": "selection", "label": "Выделение", "icon": "selection", "on": self.selection}));
        let history: Vec<Value> = self
            .chats
            .iter()
            .enumerate()
            .rev()
            .filter(|(i, c)| *i != self.current && !c.messages.is_empty())
            .map(|(_, c)| json!({"id": c.id.to_string(), "title": c.title, "note": format!("{} сообщ.", c.messages.len())}))
            .collect();
        let label = if self.model.is_empty() {
            "Выберите модель".to_owned()
        } else {
            self.model.clone()
        };
        host::panel(
            "chat",
            json!({
                "type": "chat",
                "title": if chat.title.is_empty() { "Новый разговор".to_owned() } else { chat.title.clone() },
                "messages": messages,
                "busy": self.busy,
                "placeholder": "Спросите о коде…",
                "busy_placeholder": "Следующий вопрос можно написать сразу…",
                "chips": chips,
                "model": {"value": format!("{}|{}", self.provider.name(), self.model), "label": label, "options": self.options()},
                "suggestions": [
                    {"id": "explain", "label": "Объяснить выделенное"},
                    {"id": "review", "label": "Найти ошибки"},
                    {"id": "improve", "label": "Улучшить код"},
                ],
                "empty": "Спросите о коде — ассистент видит текущий файл или выделение, если включить их ниже.",
                "history": history,
                "agents": true,
            }),
        )
    }

    fn quick(&mut self, id: &str) -> Result<(), String> {
        let prompt = quick(id).ok_or("неизвестное действие")?;
        if host::selected_text()?.trim().is_empty() {
            return Err("Сначала выделите код в редакторе.".into());
        }
        self.ask(prompt, false, true)
    }
}

impl Plugin for Assistant {
    fn command(&mut self, id: &str) -> Result<(), String> {
        self.load();
        self.error.clear();
        host::show_panel("chat")?;
        if quick(id).is_some()
            && let Err(e) = self.quick(id)
        {
            self.error = e;
        }
        self.show()
    }

    fn panel_open(&mut self, _panel: &str) -> Result<(), String> {
        self.load();
        if self.models_of(self.provider).is_empty() && self.service().is_ok() {
            let _ = self.fetch_models();
        }
        self.show()
    }

    fn panel_event(&mut self, _panel: &str, id: &str, value: &Value) -> Result<(), String> {
        self.load();
        let field = |k: &str| value[k].as_str().unwrap_or_default().to_owned();
        self.error.clear();
        let result = match id {
            "send" => {
                let (file, selection) = (self.file, self.selection);
                self.ask(&field("text"), file, selection)
            }
            "chip" => {
                match field("id").as_str() {
                    "file" => self.file = !self.file,
                    _ => self.selection = !self.selection,
                }
                self.save();
                Ok(())
            }
            "model" => {
                let chosen = field("value");
                let (provider, model) = chosen.split_once('|').unwrap_or((&chosen, ""));
                self.provider = Provider::from_name(provider);
                self.model = model.to_owned();
                self.save();
                if self.model.is_empty() {
                    self.fetch_models()
                } else {
                    Ok(())
                }
            }
            "models" => self.fetch_models(),
            "suggest" => self.quick(&field("id")),
            "new" => {
                if !self.chat().messages.is_empty() {
                    self.counter += 1;
                    let id = self.counter;
                    self.chats.push(Chat {
                        id,
                        ..Chat::default()
                    });
                    self.current = self.chats.len() - 1;
                    self.chats.retain(|c| !c.messages.is_empty() || c.id == id);
                    self.current = self.chats.iter().position(|c| c.id == id).unwrap_or(0);
                    if self.chats.len() > 30 {
                        self.chats.remove(0);
                        self.current -= 1;
                    }
                    self.save();
                }
                Ok(())
            }
            "history" => {
                let wanted: u64 = field("id").parse().unwrap_or(u64::MAX);
                if let Some(index) = self.chats.iter().position(|c| c.id == wanted) {
                    if self.chat().messages.is_empty() {
                        self.chats.remove(self.current);
                    }
                    self.current = self
                        .chats
                        .iter()
                        .position(|c| c.id == wanted)
                        .unwrap_or(index);
                    self.save();
                }
                Ok(())
            }
            "insert" => host::replace_selection(&field("code")),
            "tab" => host::open_tab(
                &format!("ответ.{}", extension(&field("lang"))),
                &field("code"),
            ),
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
