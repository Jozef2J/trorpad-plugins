# PHP · LSP

Use PHP diagnostics, member completion and go-to-definition in TrorPad over SFTP. Requires TrorPad 0.69.0 or newer, shell access on the SSH host and a separately installed Intelephense executable. The plugin does not install software on your host.

1. Make sure `command -v intelephense` works from a non-interactive SSH session and the project has a normal absolute path on both SFTP and SSH.
2. Open an SFTP connection in TrorPad and open a PHP file up to 2 MiB.
3. Choose **Plugins → PHP · LSP** or press **Ctrl+Alt+L**. Check the host and project root, then click **Allow launch**. Select a project folder you trust. The server may index its contents.
4. Choose a diagnostic to jump to the line. An unambiguous method name correction can be applied to the open buffer. Save with Ctrl+S when ready.
5. Press **Ctrl+Alt+Space** for completions. Click a suggestion to insert it. With the panel active, **F12** opens the definition on this host. **Alt+Left** returns to the call site.

The language server runs on the approved host via a separate SSH channel using `intelephense --stdio`. It sees the contents of the PHP files you open in that project, including unsaved edits. The plugin does not receive your SSH credentials. Use the panel menu to revoke access or disable the plugin. Closing the panel or disconnecting also ends the grant. FTP-only and SFTP-only accounts without shell access cannot run the server.

## Русский

Диагностика PHP, подсказки методов и переход к определению в TrorPad по SFTP. Нужен TrorPad 0.69.0 или новее, доступ к командной оболочке по SSH и установленный на сервере Intelephense. Плагин ничего не устанавливает на хост.

1. Проверьте, что `command -v intelephense` доступен в неинтерактивном SSH-сеансе, а у проекта одинаковый абсолютный путь в SFTP и SSH.
2. Подключитесь по SFTP и откройте PHP-файл до 2 МиБ.
3. Выберите **Плагины → PHP · LSP** или нажмите **Ctrl+Alt+L**. Проверьте хост и корень проекта, нажмите **Разрешить запуск**. Выбирайте доверенную папку проекта. Сервер может индексировать её содержимое.
4. Щёлкните по сообщению диагностики для перехода к строке. Если нашёлся один вариант исправления имени метода, его можно применить в редакторе и сохранить по Ctrl+S.
5. **Ctrl+Alt+Space** открывает подсказки. Нажмите на нужный вариант для вставки. При активной панели **F12** открывает определение на том же хосте. **Alt+Left** возвращает к месту вызова.

TrorPad запускает `intelephense --stdio` на выбранном хосте через отдельный канал SSH. Языковой сервер видит открываемые PHP-файлы этого проекта, включая несохранённые изменения. Плагин не получает данные для входа. В меню панели можно отозвать доступ или отключить плагин. При закрытии панели или отключении хоста разрешение сбрасывается. Для FTP и учётных записей SFTP без доступа к командной оболочке запуск недоступен.
