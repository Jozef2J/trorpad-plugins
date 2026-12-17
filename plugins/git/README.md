# Git

**English** · [Русский](#git-по-русски)

Git and GitHub/GitLab right inside TrorPad: changes, commits, branches, marks of changed lines, your repositories, pull requests, issues and builds — and editing files on GitHub and GitLab without a copy on disk. Needs TrorPad 0.58 or newer.

Open the panel: **Plugins → Git**, or **Ctrl+Shift+G**.

The plugin's own panel is in Russian; the button names below are their English translations.

## Connect GitHub or GitLab

1. Create a personal access token:
   - **GitHub:** [Settings → Personal access tokens → Fine-grained tokens](https://github.com/settings/personal-access-tokens/new). Repository access: all repositories or the ones you need. Permissions: **Contents**, **Pull requests**, **Issues** — read and write; **Actions** and **Metadata** — read. To create repositories from TrorPad, also **Administration** — read and write.
   - **GitLab:** User settings → Access tokens, scopes **api** and **write_repository**. For your own GitLab server, type its address in the panel.
2. Paste the token into the Git panel and press **Connect**.

The token goes straight to the system password store (Windows Credential Manager, macOS Keychain, Linux Secret Service). The plugin never sees it: TrorPad adds it to requests to GitHub/GitLab and to `pull`, `push` and `fetch` itself, so no separate Git sign-in is needed.

### Several accounts

Every token you connect is saved. The **⋯** menu of the repository list has:

- **Switch: …** — go to another saved account;
- **Connect another token…** — add an account;
- **Sign out** — leave the current account; the token stays saved, and the sign-in screen shows it under **Saved connections** with a **Connect** button;
- **Delete token …** — remove the saved token for good (asks first). A saved token can also be deleted with the trash icon on the sign-in screen.

A new token for an account you already have replaces the old one.

## Your repositories

The list shows every repository the token can reach, with search and filters (**All**, **Mine**, **Organizations**, **On disk**). Click a repository to see:

- **Open** — the first time it downloads a copy to `Documents/TrorPad/repos/<name>` (change the folder in the plugin settings) and opens it as the project; later it just opens the copy. Needs Git installed.
- **Edit on GitHub** — work on the site without a copy (see below). Git is not needed.

At the bottom: **Clone by address…** for any repository, and **New repository on GitHub…**.

## Separate panels

In TrorPad 0.62 or later, right-click a Git tab and choose **Open in a separate panel**. Drag its title to another tab or to an edge to split the view. For example, keep branches on the left and the graph below the editor. Reopen a closed panel from **Plugins → Git**. The layout is saved with the editor. All panels use the same local project or online repository. Opening a separate panel leaves the main tab selected.

## An open repository

Local and direct repositories use the same tabs. Requests, issues and builds require a connected account.

- **Files** opens files and their history.
- **Changes** supports local staging, unstaging, discard, commit and amend. In direct mode review queued edits and send them together.
- **Graph** shows commit details, changed files and comparisons. Direct history follows the active branch or file, 50 commits per page up to 1,200.
- **Branches** switches, compares and creates branches, including from a commit. Direct mode lists up to 100 branches. Send or discard queued edits before switching.
- **Requests** lists pull and merge requests with checks, diffs, comments on the site and merge actions. Check out a request locally or create one from the current branch.
- **Issues** lets you create, close and reopen issues.
- **Builds** refreshes every 30 seconds while visible. Select a run to read job logs (up to 100 jobs and 500,000 characters per log). Confirm before canceling an active run or retrying a completed GitHub run or failed or canceled GitLab jobs. GitHub requires **Actions** write access to cancel or rerun.

Staging, stash, conflict resolution and rebase require a local copy.

### Local line history and worktrees

- Pause on a saved line for the author, date and short commit ID. Hover for the subject. Turn this off in Git settings. The annotation is hidden while the file has unsaved edits.
- In **Changes**, open the hunk view for a modified text file. Click any combination of added and removed lines within a hunk. Shift selects a range. For a replacement, select both sides. Stage or unstage the selection after reviewing the patch. The working file stays intact.
- Under **Branches**, create a new branch in a separate worktree or right-click an existing branch to open it in a worktree. Git creates a sibling folder. Select a worktree to open it. The context menu removes a clean linked worktree while keeping the branch. Save and close its files first. The current, primary and locked worktrees are protected.
- **Requests** marks pull requests from Dependabot in the latest 100 GitHub results for each state, including when working directly.

### Review and prepare changes

Open a repository root. If both project folders are open, select the repository at the top of the Git panel. Each folder keeps a separate commit message. Select a modified file for a side-by-side comparison, or right-click it to stage individual hunks. Use the graph to inspect commits and compare revisions.

Select a text conflict to review ours, base and theirs. Resolve each block or edit the result directly. Apply it to the editor, save and stage. This view supports UTF-8 files up to 128 KiB.

For interactive rebase, start with a clean branch and select the commit before the range. Choose **Rebase commits after this one**, reorder the rows and choose pick, edit, squash, fixup or drop. Review the plan before confirming. This rewrites local history. Use a linear range of up to 100 commits. During a pause, amend the commit or resolve and stage conflicts, then continue or abort.

## Edit on GitHub or GitLab without a copy

The panel shows the repository's files. Click a file — it opens in an editor tab marked **GitHub · branch**. **Save** (Ctrl+S) does not write anywhere yet: the file joins the list **Not sent to GitHub**. Open **Changes** to review your edits before sending.

1. Write a commit message.
2. Choose **To branch main** or **New branch and pull request** (the default, safer).
3. Press **Commit on GitHub** — all files go in one commit. With a new branch, a pull request is created and opened in the browser.

**Discard edits** empties the list (close the tabs without saving). The branch button switches the branch you edit.

## Marks of changed lines

Next to the line numbers: green — added, yellow — changed, red — removed lines. Click a mark to see what was there before and to undo that change. Turn the marks off in the plugin settings.

## If something does not work

- **"Git is not installed"** — install Git from [git-scm.com](https://git-scm.com/) and press refresh; restarting TrorPad is not needed.
- **401 / "the token did not fit"** — the token expired or was copied incompletely; connect a new one.
- **403 / 404** — the token has no access to this repository or lacks a permission from the list above.
- **"This version of the Git plugin works in TrorPad 0.58 and newer"** — update TrorPad: Help → Check for updates.

---

## Git по-русски

Git и GitHub/GitLab прямо в TrorPad: изменения, коммиты, ветки, отметки изменённых строк, ваши репозитории, запросы на слияние, задачи и сборки — и правка файлов на GitHub и GitLab без копии на диске. Нужен TrorPad 0.58 или новее.

Открыть панель: **Плагины → Git** или **Ctrl+Shift+G**.

## Подключить GitHub или GitLab

1. Создайте личный токен доступа:
   - **GitHub:** [Settings → Personal access tokens → Fine-grained tokens](https://github.com/settings/personal-access-tokens/new). Доступ к репозиториям: все или нужные. Права: **Contents**, **Pull requests**, **Issues** — чтение и запись; **Actions** и **Metadata** — чтение. Чтобы создавать репозитории из TrorPad, ещё **Administration** — чтение и запись.
   - **GitLab:** настройки пользователя → Access tokens, права **api** и **write_repository**. Для своего сервера GitLab впишите в панели его адрес.
2. Вставьте токен в панель Git и нажмите **Подключить**.

Токен сразу попадает в системное хранилище паролей (диспетчер учётных данных Windows, связка ключей macOS, Secret Service в Linux). Плагин его не видит: TrorPad сам подставляет токен в запросы к GitHub/GitLab и в `pull`, `push` и `fetch`, поэтому отдельный вход в Git не нужен.

### Несколько аккаунтов

Каждый подключённый токен сохраняется. В меню **⋯** списка репозиториев:

- **Переключиться: …** — перейти на другой сохранённый аккаунт;
- **Подключить ещё один токен…** — добавить аккаунт;
- **Отключиться** — выйти из текущего аккаунта; токен остаётся сохранённым, а на экране входа он виден в **Сохранённых подключениях** с кнопкой **Подключить**;
- **Удалить токен …** — удалить сохранённый токен насовсем (с подтверждением). Удалить токен можно и значком корзины на экране входа.

Новый токен для уже подключённого аккаунта заменяет старый.

## Ваши репозитории

В списке — все репозитории, доступные по токену, с поиском и фильтрами (**Все**, **Мои**, **Организации**, **На диске**). Щёлкните репозиторий:

- **Открыть** — в первый раз скачивает копию в `Документы/TrorPad/repos/<имя>` (папку можно сменить в настройках плагина) и открывает её как проект; дальше просто открывает копию. Нужен установленный Git.
- **Править на GitHub** — работа прямо на сайте без копии (см. ниже). Git не нужен.

Внизу: **Клонировать по адресу…** для любого репозитория и **Новый репозиторий на GitHub…**.

## Отдельные панели

В TrorPad 0.62 и новее щёлкните по вкладке Git правой кнопкой и выберите **Открыть в отдельной панели**. Перетащите заголовок к другой вкладке или к краю окна для разделения. Например, оставьте ветки слева, а граф под редактором. Закрытую панель можно вернуть через **Плагины → Git**. Редактор запоминает раскладку. Все панели работают с общим локальным проектом или сетевым репозиторием. При открытии отдельной панели основная вкладка остаётся выбранной.

## Открытый репозиторий

При работе с локальной копией и напрямую доступны одинаковые вкладки. Для запросов, задач и сборок подключите аккаунт.

- **Файлы** открывает файлы и их историю.
- **Изменения** позволяет подготовить, отменить и зафиксировать правки локально или проверить очередь и отправить её одним коммитом при прямой работе.
- **Граф** показывает коммиты и изменённые файлы, позволяет сравнить ревизии. Напрямую загружается история выбранной ветки или файла по 50 коммитов, до 1200.
- **Ветки** позволяет переключать, сравнивать и создавать ветки, в том числе от выбранного коммита. Напрямую доступно до 100 веток. Перед переключением отправьте или отмените правки в очереди.
- **Запросы** показывает запросы на слияние, проверки, разницу и ссылку на комментарии. Можно создать запрос, слить его или перейти на его ветку локально.
- **Задачи** позволяет создать, закрыть и снова открыть задачу.
- **Сборки** обновляется каждые 30 секунд, пока вкладка видна. Выберите запуск для просмотра логов до 100 заданий, до 500 000 символов в каждом. После подтверждения можно отменить активную сборку, перезапустить завершённую на GitHub или повторить сбойные и отменённые задания GitLab. Для отмены и перезапуска на GitHub нужно право записи **Actions**.

Для работы с индексом, stash, конфликтами и rebase нужна локальная копия.

### Авторство строк и рабочие папки

- Задержите курсор на строке сохранённого файла. Рядом появятся автор, дата и короткий хеш. Наведите мышь на подпись для просмотра темы коммита. Функцию можно отключить в настройках Git. При несохранённых правках подпись скрывается.
- На вкладке **Изменения** откройте **Изменения по фрагментам** для изменённого текстового файла. Щелчками выберите любые добавления и удаления внутри фрагмента. Shift выделяет диапазон. Для замены строки выберите обе стороны. Можно подготовить строки или убрать их из индекса после просмотра патча. Рабочий файл останется прежним.
- В отдельной рабочей папке можно параллельно работать с другой веткой. На вкладке **Ветки** создайте ветку в отдельной папке или нажмите правой кнопкой по существующей ветке. Рабочая папка появится рядом с основной. Щелчок по папке открывает её. Удаление через контекстное меню сохраняет ветку. Перед удалением сохраните и закройте файлы. Основную, текущую, заблокированную папку и папку с локальными правками удалить нельзя.
- Во вкладке **Запросы** отмечены PR от Dependabot среди последних 100 результатов GitHub для каждого состояния, в том числе при прямой работе.

### Проверка и подготовка изменений

Откройте корневую папку репозитория. Если открыты обе папки проекта, выберите нужную вверху панели Git. У каждой свой черновик коммита. Щелчок по изменённому файлу открывает сравнение рядом. Чтобы подготовить только часть правок, нажмите правой кнопкой и выберите **Изменения по фрагментам**. В графе можно изучать и сравнивать коммиты.

Щёлкните по текстовому конфликту, чтобы увидеть нашу версию, общую базу и их версию. Выбирайте блоки или правьте результат вручную. Перенесите результат в редактор, сохраните и добавьте в индекс. Поддерживаются файлы UTF-8 до 128 КиБ.

Для интерактивного rebase нужна чистая ветка. Выберите в графе коммит перед нужным диапазоном и нажмите **Rebase после коммита…**. Расставьте строки по порядку и выберите pick, edit, squash, fixup или drop. Проверьте план перед подтверждением. Операция переписывает локальную историю. Доступно до 100 коммитов без слияний. При остановке исправьте коммит или разрешите конфликты, подготовьте файлы и продолжите либо прервите операцию.

## Правка на GitHub или GitLab без копии

В панели — файлы репозитория. Щёлкните файл — он откроется во вкладке с пометкой **GitHub · ветка**. **Сохранить** (Ctrl+S) пока никуда не пишет: файл попадает в список **Не отправлено на GitHub**. Проверьте правки во вкладке **Изменения** перед отправкой.

1. Напишите сообщение коммита.
2. Выберите **В ветку main** или **Новая ветка и запрос на слияние** (по умолчанию, так безопаснее).
3. Нажмите **Зафиксировать на GitHub** — все файлы уйдут одним коммитом. С новой веткой создаётся запрос на слияние и открывается в браузере.

**Отменить правки** очищает список (вкладки закройте без сохранения). Кнопка ветки переключает ветку, которую вы правите.

## Отметки изменённых строк

Рядом с номерами строк: зелёная — добавленные, жёлтая — изменённые, красная — удалённые строки. Щёлкните отметку, чтобы увидеть, что было раньше, и отменить это изменение. Отключить отметки можно в настройках плагина.

## Если что-то не работает

- **«Git не установлен»** — установите Git с [git-scm.com](https://git-scm.com/) и нажмите «обновить»; перезапускать TrorPad не нужно.
- **401 / «Токен не подошёл»** — токен истёк или скопирован не полностью; подключите новый.
- **403 / 404** — у токена нет доступа к этому репозиторию или не хватает права из списка выше.
- **«Эта версия плагина Git работает в TrorPad 0.58 и новее»** — обновите TrorPad: Справка → Проверить обновления.
