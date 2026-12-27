# Code Intelligence

Updates PHP · LSP in place. Requires TrorPad 0.70.0 or later and Node.js 22+ with npm on the computer running the editor. Open a local, FTP, FTPS or SFTP file up to 2 MiB. No server installation or SSH shell is needed.

1. Press **Ctrl+Alt+L**. Check the project root and allow local analysis. On first use the editor downloads pinned language tools with npm. Internet access to the npm registry is required.
2. Keep the folder list empty to analyse open files only. Enter relative folders such as `src, local/lib` for cross-file navigation. Use trusted code only. The editor makes a temporary copy of selected sources on your computer. The index is bounded to 24 MiB and 1,200 files. Open files include unsaved edits. Refresh the index after changing dependencies.
3. Use **Ctrl+Alt+Space** for completions and **F12** for definitions with the panel active. **Alt+Left** returns to the call site. Features depend on the language and locally available definitions. Apply corrections to the buffer and save separately.
4. Choose **Language packs** to switch PHP, Python, JS/TS, jQuery types, HTML, CSS/SCSS/Less and JSON/JSONC on or off. Revoke project access under **Project index**. Project permissions and language switches are session settings. Closing the panel stops analysis. No credentials are passed to the plugin.

## Русский

Обновляет PHP · LSP с сохранением идентификатора. Нужны TrorPad 0.70.0 или новее, Node.js 22+ и npm на компьютере с редактором. Поддерживаются файлы до 2 МиБ на компьютере и по FTP, FTPS, SFTP. Устанавливать ПО на хостинг и подключаться к оболочке SSH не требуется.

1. Нажмите **Ctrl+Alt+L**, проверьте корень проекта и разрешите локальный анализ. При первом запуске редактор скачает фиксированные версии анализаторов через npm. Нужен доступ к реестру npm.
2. Оставьте список папок пустым для анализа открытых файлов. Для переходов между файлами укажите папки относительно корня, например `src, local/lib`. Выбирайте только доверенный код. Редактор временно копирует выбранные исходники на компьютер. Ограничения индекса составляют 24 МиБ и 1200 файлов. Анализатор видит несохранённые изменения открытых файлов. После изменения зависимостей обновите индекс.
3. **Ctrl+Alt+Space** открывает подсказки. При активной панели **F12** открывает определение, **Alt+Left** возвращает к вызову. Возможности зависят от языка и доступных определений. Исправление меняет открытый текст, сохранение выполняется отдельно.
4. В разделе «Языки» можно включить PHP, Python, JS/TS, типы jQuery, HTML, CSS/SCSS/Less и JSON/JSONC. В разделе «Индекс проекта» можно отозвать доступ. Разрешения и выбор языков действуют в текущем сеансе. Закрытие панели останавливает анализ. Плагин не получает данные для входа.
