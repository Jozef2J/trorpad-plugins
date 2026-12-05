# AI assistant

**English** · [Русский](#ии-ассистент)

A chat about your code with Claude (Anthropic), OpenAI, Ollama or any OpenAI-compatible service (DeepSeek, Qwen, LM Studio…). It can see the current file or the selection, and code from an answer goes into the editor with one click.

Open the chat: **Plugins → AI assistant**, or **Ctrl+Alt+I**.

The plugin's own panel is in Russian; the button names below are their English translations.

## Setting up

1. Open **Plugins → AI assistant → Settings…**.
2. Fill in the service you use:
   - **Anthropic** or **OpenAI** — your API key;
   - **Ollama** — the address of your Ollama (by default `http://localhost:11434`), no key needed;
   - **Other OpenAI-compatible service** — its address and key.
3. In the chat, choose a model in the list under the input field. **Load model list** fetches the models your key can use.

Keys are kept in the system password store; the plugin sends them only to the service you chose.

In the settings you can also limit the length of answers and add your own instructions for the assistant (for example, "answer in English, code without comments").

## Asking

- Type a question and press **Enter** (Shift+Enter — new line).
- The chips **Current file** and **Selection** under the field decide what the assistant sees. Turn them on or off before sending.
- Quick actions for selected code: **Explain the selection**, **Find bugs**, **Improve the code** (also in **Plugins → AI assistant** and the command palette).

## Using an answer

Every code block in an answer has three buttons: **copy**, **open in a new tab**, and **insert into the editor** (replaces the selection, or inserts at the cursor).

**+** starts a new conversation; **History** brings back earlier ones.

## If something does not work

- **"The service did not accept the API key"** — check the key in the settings.
- **429** — too many requests, or the account balance has run out.
- **404** — check the service address and the model name.

---

## ИИ-ассистент

Чат о вашем коде с Claude (Anthropic), OpenAI, Ollama или любым сервисом, совместимым с OpenAI (DeepSeek, Qwen, LM Studio…). Видит текущий файл или выделение, а код из ответа вставляется в редактор одной кнопкой.

Открыть чат: **Плагины → ИИ-ассистент** или **Ctrl+Alt+I**.

## Настройка

1. Откройте **Плагины → ИИ-ассистент → Настройки…**.
2. Заполните нужный сервис:
   - **Anthropic** или **OpenAI** — ваш ключ API;
   - **Ollama** — адрес вашей Ollama (по умолчанию `http://localhost:11434`), ключ не нужен;
   - **Другой сервис, совместимый с OpenAI** — его адрес и ключ.
3. В чате выберите модель в списке под полем ввода. **Загрузить список моделей** покажет модели, доступные по вашему ключу.

Ключи хранятся в системном хранилище паролей; плагин отправляет их только выбранному сервису.

В настройках можно ограничить длину ответа и добавить свои указания ассистенту (например, «отвечай по-русски, код без комментариев»).

## Как спрашивать

- Напишите вопрос и нажмите **Enter** (Shift+Enter — новая строка).
- «Чипсы» **Текущий файл** и **Выделение** под полем решают, что увидит ассистент. Включите или выключите их перед отправкой.
- Быстрые действия для выделенного кода: **Объяснить выделенное**, **Найти ошибки**, **Улучшить код** (они же в меню **Плагины → ИИ-ассистент** и в палитре команд).

## Как пользоваться ответом

У каждого блока кода в ответе три кнопки: **копировать**, **открыть в новой вкладке** и **вставить в редактор** (заменит выделение или вставит у курсора).

**+** начинает новый разговор, **История** возвращает прошлые.

## Если что-то не работает

- **«Сервис не принял ключ API»** — проверьте ключ в настройках.
- **429** — слишком много запросов или закончились средства на счёте.
- **404** — проверьте адрес сервиса и название модели.
